use std::sync::Arc;

use oxitide_audio::cache::DiskCache;
use oxitide_audio::devices::DeviceGroup;
use oxitide_audio::dsp::{DspSettings, TransitionStyle};
use oxitide_audio::engine::{Engine, EngineCmd, EngineEvent};
use oxitide_audio::fetch::HttpFetcher;
use oxitide_audio::output::{ExclusiveFallback, OutputDevice, OutputMode};
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_core::{
    AlbumDetail, AlbumQuery, AlbumRef, AlbumSummary, ArtRef, ArtistDetail, ArtistLink, ArtistQuery,
    ArtistRef, ArtistSummary, FavoriteRefs, FolderEntry, GenreHit, Library, Page, Paged,
    PlaylistRef, SearchHits, Source, SourceError, SourceKey, SourceState, TrackQuery, TrackRef,
    TrackSummary,
};
use oxitide_tidal::auth::{self, SessionInfo};
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::later::{LaterEntry, LaterIds, LaterKind};
use oxitide_tidal::library::FavoriteIds;
use oxitide_tidal::pkce::{
    random_state, Pkce, PKCE_CLIENT_ID, PKCE_REDIRECT_DEEP_LINK, PKCE_REDIRECT_PASTE, TOKEN_URL,
};
use oxitide_tidal::shares::{PlaylistInvite, PlaylistMember};
use oxitide_tidal::token_store::{KeyringStatus, TokenSet, TokenStore};
use oxitide_tidal::Error;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::artwork::PaletteDto;
use crate::config::{
    clamp_catjam_scale, clamp_panel_blur, clamp_panel_dim, clamp_queue_width, AccentSource,
    CatjamCoat, Config, CoverShape, Density, DynamicColor, GlassConfig, InstrumentTone, ModeLook,
    PanelStyle, QualityDisplay, RackConfig, SidebarRecordFade, SidebarRecordSize, SourcesConfig,
    Theme, Typeface, UiMode,
};
use crate::library::admin::{self, on_plain_thread, BackupsDto, DeletePlanDto, NoticesDto, Origin};
use crate::library::earlier::{self, EarlierDto};
use crate::library::parts::{Choice, RestorePlanDto};
use crate::library::playlists::{self, DeletedPlaylistDto, PlaylistDetailDto, PlaylistDto};
use crate::lyrics::{LyricsDto, LyricsRequest};
use crate::player::{device_list_dto, OutputDeviceListDto, QualityDto};
use crate::remote::events::FavoriteChange;
use crate::sources::local::{
    blocking, pick_root, refuse_clash, root_id, show_in_folder, track_file, FolderPicker,
    LocalForgetDto, LocalRootDto, LocalSource, LocalTrackFileDto, NativeFolderPicker,
    NativeImagePicker, NativeReveal,
};
use crate::sources::playlist_transfer::{
    self, ExportReportDto, ImportReportDto, NativePlaylistFiles,
};
use crate::sources::tag_edit::{
    self, EditDto, JobEnv, JobEvents, LocalTagsDto, LocalTagsReportDto, PickedCoverDto,
    ProgressDto, RestoredDto,
};
use crate::sources::{SourceInfo, SourceRegistry};
use crate::state::{only_tidal_enabled, AppGate, AppState, PendingLogin, Player};

pub const API_BASE: &str = "https://api.tidal.com/v1/";

#[derive(Serialize)]
pub struct LoginPrompt {
    pub url: String,
}

#[derive(Serialize, Clone)]
pub struct SessionInfoDto {
    pub country_code: String,
    pub user_id: u64,
}

/// Outcome of a completed deep-link login, buffered so a cold-start result is
/// never missed by the UI.
#[derive(Clone)]
pub enum LoginOutcome {
    Success(SessionInfoDto),
    Error(String),
}

/// Which redirect an in-progress login uses: `Deep` (primary) or `Paste`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuthMode {
    Deep,
    Paste,
}

#[derive(Serialize)]
pub struct AudioStatusDto {
    pub output_mode: OutputMode,
    pub bit_perfect: bool,
    pub notice: Option<String>,
}

#[derive(Serialize)]
pub struct CacheStatusDto {
    pub dir: String,
    pub used_bytes: u64,
    /// In-flight `.part` bytes; not counted against the cap.
    pub pending_bytes: u64,
    pub max_bytes: u64,
    pub usable: bool,
    /// The raw configured `cache.dir` ("" = default), so the UI can tell when
    /// the configured directory was rejected and a fallback is in use.
    pub configured_dir: String,
    /// `configured_dir` was changed since startup; the open cache stays in
    /// `dir` until the next start.
    pub restart_pending: bool,
}

#[derive(Serialize)]
pub struct TrackPageDto {
    pub items: Vec<Track>,
    pub total: u32,
    pub offset: u32,
    pub limit: u32,
}

fn require_cache(state: &State<'_, AppState>) -> Result<Arc<DiskCache>, String> {
    state.cache().ok_or_else(|| "cache unavailable".to_string())
}

/// Verify the echoed `state` against the pending value. A present-but-wrong
/// value is always rejected; a missing value is rejected only when
/// `require_present` (the automatic deep-link path, where TIDAL always echoes
/// `state`). The manual paste redirect tolerates a missing `state`.
pub fn verify_login_state(
    expected: &str,
    redirect: &auth::RedirectOutcome,
    require_present: bool,
) -> Result<(), String> {
    match redirect.state.as_deref() {
        Some(got) if got == expected => Ok(()),
        Some(_) => Err("login state mismatch".to_string()),
        None if require_present => Err("login state missing".to_string()),
        None => Ok(()),
    }
}

/// Parse a redirect for the mode its pending login used. Deep links must be
/// `tidal://login/auth`; the paste fallback accepts the HTTPS Oops URL.
fn parse_and_check(
    login: &PendingLogin,
    redirect_url: &str,
) -> Result<auth::RedirectOutcome, String> {
    let require_state = login.redirect_uri == PKCE_REDIRECT_DEEP_LINK;
    let outcome = if require_state {
        auth::validate_redirect(redirect_url).map_err(|e| e.to_string())?
    } else {
        auth::RedirectOutcome {
            code: auth::extract_code(redirect_url).map_err(|e| e.to_string())?,
            state: auth::extract_state(redirect_url),
        }
    };
    verify_login_state(&login.state, &outcome, require_state)?;
    Ok(outcome)
}

/// Take the pending login and validate the redirect. A rejected redirect puts
/// the pending login back, so a stray/forged link cannot destroy an in-flight
/// login (spec §7).
fn take_and_validate(
    state: &AppState,
    redirect_url: &str,
) -> Result<(PendingLogin, auth::RedirectOutcome), String> {
    let login = state
        .take_pending()
        .ok_or_else(|| "no login in progress".to_string())?;
    match parse_and_check(&login, redirect_url) {
        Ok(outcome) => Ok((login, outcome)),
        Err(error) => {
            state.set_pending(login);
            Err(error)
        }
    }
}

/// The shared completion path: validate the redirect, exchange the code for
/// tokens, persist them, hand TIDAL's client to the registry, and return the
/// session. Used by both the paste-back command and the deep-link handler. The
/// engine is not touched: it was built at startup (V2-D2).
pub async fn finish_login(
    state: &AppState,
    redirect_url: String,
) -> Result<SessionInfoDto, String> {
    let (login, _redirect) = take_and_validate(state, &redirect_url)?;
    let http = oxitide_tidal::http_client();
    let tokens = auth::exchange_code(
        &http,
        TOKEN_URL,
        &login.pkce,
        &login.redirect_uri,
        &redirect_url,
    )
    .await
    .map_err(|e| e.to_string())?;
    let session = auth::fetch_session(&http, API_BASE, &tokens.access_token)
        .await
        .map_err(|e| e.to_string())?;
    // The page calls playback as soon as this returns, so the engine must exist.
    state.wait_for_player().await?;
    let store = state
        .token_store()
        .ok_or_else(|| "token store unavailable".to_string())?;
    store.save(&tokens).map_err(|e| e.to_string())?;
    save_session(saved_session_path().as_deref(), &session);
    if let (Some(live), Some(parked)) = (
        crate::session::session_path(),
        crate::session::parked_path(),
    ) {
        crate::session::unpark(&live, &parked, session.user_id);
    }
    let client = TidalClient::new(http, API_BASE, TOKEN_URL, session.clone(), tokens, store);
    state.set_client(client)?;
    state.clear_session_expired();
    crate::remote::host::session_changed(state, crate::remote::events::SessionKind::Ok);
    Ok(SessionInfoDto {
        country_code: session.country_code,
        user_id: session.user_id,
    })
}

#[tauri::command]
pub fn auth_begin(
    state: State<'_, AppState>,
    mode: Option<AuthMode>,
) -> Result<LoginPrompt, String> {
    let redirect_uri = match mode.unwrap_or(AuthMode::Deep) {
        AuthMode::Deep => PKCE_REDIRECT_DEEP_LINK,
        AuthMode::Paste => PKCE_REDIRECT_PASTE,
    };
    let pkce = Pkce::generate();
    let login_state = random_state();
    let url = pkce.login_url(PKCE_CLIENT_ID, &login_state, redirect_uri);
    state.set_pending(PendingLogin {
        pkce,
        state: login_state,
        redirect_uri: redirect_uri.to_string(),
    });
    state.clear_last_login();
    Ok(LoginPrompt { url })
}

#[tauri::command]
pub async fn auth_complete(
    state: State<'_, AppState>,
    redirect_url: String,
) -> Result<SessionInfoDto, String> {
    finish_login(&state, redirect_url).await
}

#[tauri::command]
pub fn auth_take_result(state: State<'_, AppState>) -> Result<Option<SessionInfoDto>, String> {
    match state.take_last_login() {
        None => Ok(None),
        Some(LoginOutcome::Success(session)) => Ok(Some(session)),
        Some(LoginOutcome::Error(error)) => Err(error),
    }
}

#[tauri::command]
pub fn auth_status(state: State<'_, AppState>) -> bool {
    state.is_logged_in()
}

/// TIDAL signs out. The engine and its queue are the app's, so only TIDAL's
/// session ends here: its token, its saved login, and its client and resolver
/// (`AppState::logout`). The queue follows the parked-session rule, see
/// `sign_out_queue`.
#[tauri::command]
pub fn auth_logout(state: State<'_, AppState>) -> Result<(), String> {
    sign_out(&state, saved_session_path().as_deref())
}

/// TIDAL's sign-out: the token and the saved login (`saved_session`) go, the queue
/// follows the parked-session rule (`sign_out_queue`), and TIDAL's client and resolver
/// go (`AppState::logout`). Removing TIDAL signs out the same way.
fn sign_out(state: &AppState, saved_session: Option<&std::path::Path>) -> Result<(), String> {
    // A cast plays on this login's token (TC-D2): it ends first, handed back to the PC,
    // while the client can still send `endSession` and delete its queue.
    state
        .cast
        .controller
        .stop(false, crate::cast::log::StopReason::SignedOut);
    let owner = state
        .client
        .read()
        .unwrap()
        .as_ref()
        .map(|client| client.session().user_id);
    if let Some(store) = state.token_store() {
        store.clear().map_err(|e| e.to_string())?;
    }
    if let Some(path) = saved_session {
        let _ = std::fs::remove_file(path);
    }
    let tidal_only = only_tidal_enabled(&state.sources.infos());
    let parked = crate::session::parked_path();
    if sign_out_queue(
        tidal_only,
        state.session_saver().as_deref(),
        parked.as_deref(),
        owner,
    ) {
        if let Some(player) = state.player() {
            let _ = player.engine.handle(EngineCmd::Clear);
        }
    }
    state.logout();
    // The remote keeps running so a phone shows "Sign in on the PC".
    crate::remote::host::session_changed(state, crate::remote::events::SessionKind::LoggedOut);
    Ok(())
}

/// What a TIDAL sign-out does to the queue (V2-D36, the 1.x parked-session rule).
/// With TIDAL the only enabled source, the queue is parked for the account and
/// the engine is cleared, as 1.x did at sign-out; the same account gets it back
/// at its next login (`finish_login`). With another source enabled the queue
/// stays where it is: it may hold Local tracks, and the engine is not TIDAL's to
/// stop. Returns whether the engine must be cleared.
fn sign_out_queue(
    tidal_only: bool,
    saver: Option<&crate::session::SessionSaver>,
    parked: Option<&std::path::Path>,
    owner: Option<u64>,
) -> bool {
    if !tidal_only {
        return false;
    }
    if let (Some(saver), Some(parked)) = (saver, parked) {
        saver.park(parked.to_path_buf(), owner);
    }
    true
}

/// The startup credential-store probe result, for the UI notice.
#[tauri::command]
pub fn get_keyring_status(state: State<'_, AppState>) -> Result<KeyringStatus, String> {
    Ok(state.keyring_status())
}

/// The release build's one-time first-run notice (M7-D7), or `None` when there
/// is nothing to say. Reads `migration.json`. `NOT_EXPOSED`.
#[tauri::command(async)]
pub fn get_migration_notice() -> Option<crate::migrate::MigrationNoticeDto> {
    crate::migrate::notice()
}

/// Dismisses the first-run notice: stored in `migration.json`, except a failure,
/// which is forgotten for this start only (the next start tries again).
/// `NOT_EXPOSED`.
#[tauri::command]
pub fn dismiss_migration_notice() -> Result<(), String> {
    crate::migrate::dismiss_notice(std::time::SystemTime::now())
}

/// The sources this build has, in `[sources]` order (V2-D25).
#[tauri::command]
pub fn get_sources(state: State<'_, AppState>) -> Vec<SourceInfo> {
    state.sources.infos()
}

/// Whether a browser sign-in can come back through the `tidal://` link. A preview
/// build registers no scheme (V2-D4), so it signs in by paste-back only.
#[tauri::command]
pub fn auth_deep_link_available() -> bool {
    crate::identity::REGISTERS_TIDAL_SCHEME
}

/// The operating system's 12- or 24-hour choice, for the UI's clock times; `None` when it
/// cannot be read. `NOT_EXPOSED`: a phone shows its own clock.
#[tauri::command]
pub async fn system_clock() -> Option<crate::system_clock::HourClock> {
    crate::system_clock::read().await
}

/// What the window shows at start (V2-D2, V2-D36, V2-D37). Read it after
/// `auth_restore` has returned: TIDAL's state is set there.
#[tauri::command]
pub fn get_app_gate(state: State<'_, AppState>) -> AppGate {
    state.app_gate()
}

/// Finishes onboarding (V2-D37): the marker goes into `[ui]` and the config is
/// saved, so the start gate stops asking after a restart. A config writer.
#[tauri::command]
pub fn finish_onboarding(state: State<'_, AppState>) -> Result<(), String> {
    mark_onboarded(&state, |config| config.save())
}

/// Sets the onboarding marker and saves the config first, so a failed save leaves
/// the marker unset.
fn mark_onboarded(
    state: &AppState,
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let mut config = state.config();
    if config.ui.onboarded {
        return Ok(());
    }
    config.ui.onboarded = true;
    save(&config)?;
    state.set_config(config);
    Ok(())
}

/// A TIDAL session that restores at startup is a migrated user (V2-D37): they skip
/// onboarding. Marked once, on the main thread. A failed save is logged; it does not
/// fail the restore.
async fn mark_migrated(app: &AppHandle, state: &AppState) {
    if state.config().ui.onboarded {
        return;
    }
    let outcome = on_main_thread(app, |app| {
        mark_onboarded(&app.state::<AppState>(), |config| config.save())
    })
    .await;
    if let Err(error) = outcome {
        tracing::warn!("the onboarding marker could not be saved: {error}");
    }
}

/// Enable or disable one source (V2-D2 / V2-D36).
///
/// A config writer: sync and a read-modify-write of the whole config like
/// every other setting.
#[tauri::command]
pub fn set_source_enabled(
    state: State<'_, AppState>,
    key: String,
    enabled: bool,
) -> Result<Vec<SourceInfo>, String> {
    let config = state.config();
    let section = state
        .sources
        .enable(&config.sources, &key, enabled)
        .map_err(|e| e.to_string())?;
    write_sources(&state, section)
}

/// Reorder the sources; each source must be named exactly once (V2-D11).
#[tauri::command]
pub fn set_source_order(
    state: State<'_, AppState>,
    keys: Vec<String>,
) -> Result<Vec<SourceInfo>, String> {
    let config = state.config();
    let section = state
        .sources
        .reorder(&config.sources, &keys)
        .map_err(|e| e.to_string())?;
    write_sources(&state, section)
}

/// The source a fresh start opens; it must be enabled (V2-D11).
#[tauri::command]
pub fn set_default_source(
    state: State<'_, AppState>,
    key: String,
) -> Result<Vec<SourceInfo>, String> {
    let config = state.config();
    let section = state
        .sources
        .set_default(&config.sources, &key)
        .map_err(|e| e.to_string())?;
    write_sources(&state, section)
}

/// Save a validated `[sources]` section, apply it and announce what changed.
/// Shared by the three source setters; the only config path they use.
fn write_sources(state: &AppState, section: SourcesConfig) -> Result<Vec<SourceInfo>, String> {
    let mut config = state.config();
    config.sources = section;
    config.save()?;
    let changed = state.set_config(config);
    state.sources_changed(changed);
    Ok(state.sources.infos())
}

/// The Local source the Local commands reach.
fn local_source(state: &AppState) -> Result<Arc<LocalSource>, String> {
    state
        .sources
        .local()
        .ok_or_else(|| "this build has no local source".to_owned())
}

/// Runs `work` on the main thread and waits for its answer. The config writers
/// run there, beside every other settings command, so two writers never
/// interleave their read-modify-write of the whole config (AGENTS.md).
async fn on_main_thread<T, F>(app: &AppHandle, work: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(AppHandle) -> Result<T, String> + Send + 'static,
{
    let (reply, answer) = tokio::sync::oneshot::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let _ = reply.send(work(handle));
    })
    .map_err(|error| error.to_string())?;
    answer
        .await
        .unwrap_or_else(|_| Err("the window closed before the change was saved".to_owned()))
}

/// Adds a library folder chosen in the native dialog (V2-D37). The dialog runs
/// in Rust, so the webview never names a path. A network folder, or one that
/// overlaps a configured folder, is refused by name; a cancelled dialog returns
/// `None`. The new folder's scan starts at once.
#[tauri::command]
pub async fn local_add_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<LocalRootDto>, String> {
    let picker = NativeFolderPicker(app.clone());
    add_library_folder(app, &state, &picker).await
}

/// Perf scenarios of the Local source (V2-D42): adds the generated library as the user
/// would, without the dialog. Only in a perf run with a data root of its own, so a path
/// from the webview can never reach the user's library folders.
#[tauri::command]
pub async fn perf_add_library(
    app: AppHandle,
    state: State<'_, AppState>,
    path: std::path::PathBuf,
) -> Result<(), String> {
    if crate::perf::data_root().is_none() {
        return Err("no perf data root".into());
    }
    add_library_folder(app, &state, &GivenFolder(path))
        .await
        .map(|_| ())
}

/// A folder named up front, in place of the dialog.
struct GivenFolder(std::path::PathBuf);

impl FolderPicker for GivenFolder {
    fn pick_folder(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<std::path::PathBuf>> + Send + '_>>
    {
        Box::pin(std::future::ready(Some(self.0.clone())))
    }
}

/// Picks a folder, saves it as a library folder and starts its scan.
async fn add_library_folder(
    app: AppHandle,
    state: &AppState,
    picker: &dyn FolderPicker,
) -> Result<Option<LocalRootDto>, String> {
    let source = local_source(state)?;
    // A folder is only saved when it can be scanned.
    source.require_host()?;
    let lookup = source.lookup();
    let existing = state.config().local.roots;
    // The dialog is the only await here. The volume queries and the clash check
    // run on the blocking pool inside `pick_root`.
    let Some(root) = pick_root(picker, lookup, existing).await? else {
        return Ok(None);
    };
    let (saved, target) = (root.clone(), Arc::clone(&source));
    // The folders can change while the dialog is open, so the clash check runs
    // again here. The main thread asks the OS nothing: the names come from the
    // config.
    on_main_thread(&app, move |app| {
        let state = app.state::<AppState>();
        let _change = target.begin_folder_change()?;
        let mut config = state.config();
        refuse_clash(&config.local.roots, &saved)?;
        config.local.roots.push(saved);
        config.save()?;
        let roots = config.local.roots.clone();
        let changed = state.set_config(config);
        state.sources_changed(changed);
        target.set_roots(roots);
        crate::sources::local::announce(&state);
        Ok(())
    })
    .await?;
    if let Err(error) = source.scan_folder(&root) {
        tracing::warn!("the new library folder is scanned at the next start: {error}");
    }
    // The presence lookup, the view's paths and the drive's class ask the OS: the
    // blocking pool.
    let view_source = Arc::clone(&source);
    let marked = state.config().local.read_beside_playback;
    blocking(move || {
        view_source.refresh_presence();
        let views: Vec<_> = view_source
            .folder_views()
            .into_iter()
            .filter(|view| view.root == root)
            .collect();
        crate::sources::local::root_rows(views, view_source.lookup().as_ref(), &marked)
            .into_iter()
            .next()
    })
    .await
}

/// The library folders with their state, indexed file counts (V2-D38) and drive marks
/// (M6 T51). The presence lookup and the drives' classes ask the OS, so they run on the
/// blocking pool.
#[tauri::command]
pub async fn local_roots(state: State<'_, AppState>) -> Result<Vec<LocalRootDto>, String> {
    let source = local_source(&state)?;
    let marked = state.config().local.read_beside_playback;
    blocking(move || {
        source.refresh_presence();
        crate::sources::local::root_rows(source.folder_views(), source.lookup().as_ref(), &marked)
    })
    .await
}

/// Marks one drive to be read beside playback, or clears its mark (M6 T51): the analysis
/// then reads the files on an external disk that seeks or does not say it is an SSD while
/// one of them plays (`analysis::rules::same_drive_yields`). `volume_id` is a folder row's
/// `volume_id`; setting a mark needs a library folder on that drive (memory, no OS query),
/// clearing one always works. The drive's class is not checked here (a storage query): a
/// mark on another class is stored and changes nothing. It counts from the job's next
/// pick; a file in flight on a drive whose mark is cleared is abandoned at the helper's
/// next look, as any same-drive clash. A config writer. `NOT_EXPOSED`.
#[tauri::command]
pub fn local_read_beside_playback(
    state: State<'_, AppState>,
    volume_id: String,
    on: bool,
) -> Result<(), String> {
    write_read_beside_playback(&state, &volume_id, on, |config| config.save())
}

fn write_read_beside_playback(
    state: &AppState,
    volume_id: &str,
    on: bool,
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let volume = oxitide_local::volume::VolumeId::from_stored(volume_id);
    if on
        && !state
            .config()
            .local
            .roots
            .iter()
            .any(|root| root.volume == volume)
    {
        return Err(format!("no library folder is on the drive {volume_id}"));
    }
    write_analysis(
        state,
        |local| local.mark_read_beside_playback(&volume, on),
        save,
    )
}

/// Removes a library folder (V2-D38). The folder leaves the sources first, its
/// rows are forgotten, and the config drops it last, so a crash in between
/// leaves the folder configured, and its rows come back at the next start. A
/// failure in either step puts the folder back. The tracks it held stay in
/// history and favorites, where they show as unavailable.
#[tauri::command]
pub async fn local_remove_root(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    let source = local_source(&state)?;
    let save_app = app.clone();
    let outcome = source
        .remove_folder(&id, move |root| async move {
            on_main_thread(&save_app, move |app| {
                let state = app.state::<AppState>();
                let mut config = state.config();
                config
                    .local
                    .roots
                    .retain(|existing| root_id(existing) != root_id(&root));
                // A drive no folder is on any more loses its mark (M6 T51).
                config.local.keep_marks_of_folders();
                config.save()?;
                let changed = state.set_config(config);
                state.sources_changed(changed);
                crate::sources::local::announce(&state);
                Ok(())
            })
            .await
        })
        .await;
    // The host can announce the folder's absence while the removal runs, and a
    // failed removal restores the folder, so the state is announced on both
    // outcomes before the result is returned.
    crate::sources::local::announce(&state);
    outcome.map(|_| ())
}

/// Queues a rescan of every library folder (V2-D8). Returns once it is queued.
#[tauri::command(async)]
pub fn local_rescan(state: State<'_, AppState>) -> Result<(), String> {
    local_source(&state)?.rescan_all()
}

/// "Forget missing tracks" (V2-D7, V2-D31): removes the unavailable locations and the
/// tracks left with none. With `also_dangling`, the Local favorites whose item is then
/// gone go too, after a `forget-missing` backup set; that is refused while a library
/// folder's drive is away, because its tracks are missing for now, not gone.
#[tauri::command]
pub async fn local_forget_missing(
    state: State<'_, AppState>,
    also_dangling: bool,
) -> Result<LocalForgetDto, String> {
    let source = local_source(&state)?;
    if !also_dangling {
        let report = source.forget_missing().await?;
        crate::sources::local::announce(&state);
        return Ok(LocalForgetDto::from(report));
    }
    source.require_host()?;
    let library = state.library()?;
    let probe = Arc::clone(&source);
    blocking(move || probe.refresh_presence()).await?;
    if source.any_folder_absent() {
        return Err(
            "a library folder's drive is not connected: connect it first, so that the favorites of its tracks are not taken for gone"
                .to_owned(),
        );
    }
    on_plain_thread(admin::forget_missing_set).await??;
    let (report, dangling) = source.forget_missing_and_dangling(library).await?;
    crate::sources::local::announce(&state);
    if dangling.playlist_entries > 0 {
        state.playlists_changed(None);
    }
    Ok(LocalForgetDto {
        favorites: dangling.favorites,
        playlist_entries: dangling.playlist_entries,
        ..LocalForgetDto::from(report)
    })
}

/// The file of a local track: its path while its drive is connected, the drive's label and
/// badge, and the format, size, duration and copies from the index (V2-D18, V2-D41). The
/// phone remote does not show these yet, so the command is `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_track_file(
    state: State<'_, AppState>,
    track: TrackRef,
) -> Result<LocalTrackFileDto, String> {
    track_file(local_source(&state)?, track).await
}

/// "Show in folder" for a local track (V2-D41): reveals its primary copy in the file
/// manager. The opener is called from Rust, so the webview needs no capability for it. A
/// drive that is away is refused by name.
#[tauri::command]
pub async fn local_show_in_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    track: TrackRef,
) -> Result<(), String> {
    let source = local_source(&state)?;
    show_in_folder(source, track, Arc::new(NativeReveal(app))).await
}

/// The event of a tag write job's progress (V2-D39): `{job, done, total, waiting}`.
pub const LOCAL_TAGS_PROGRESS_EVENT: &str = "local_tags_progress";

/// Reads the full tag set of local tracks from their files (V2-D39, V2-D29: not the
/// index): the editor's values, whether each file can be edited, and its embedded cover.
/// A ref that does not resolve, or a file that cannot be read, is an entry with an
/// `error`, never a failed call. The files are read on the blocking pool. `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_tags_read(
    state: State<'_, AppState>,
    refs: Vec<TrackRef>,
) -> Result<Vec<LocalTagsDto>, String> {
    let source = local_source(&state)?;
    let env = tag_edit_env(&source)?;
    blocking(move || tag_edit::read_tags(&env, &refs)).await
}

/// The cover picker of the tag editor: the native dialog is shown from Rust (JPEG or
/// PNG), the image is read and checked, and kept behind an opaque token that the change
/// names. Answers the token, the MIME type, the size and a small preview, or `None` when
/// the dialog was cancelled. The webview never sends image bytes or a path to read.
#[tauri::command]
pub async fn local_tags_pick_cover(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<PickedCoverDto>, String> {
    let source = local_source(&state)?;
    let picker = NativeImagePicker(app);
    tag_edit::pick_cover(&picker, Arc::clone(source.tag_editing())).await
}

/// Writes tags into local files, file by file in the order given, each atomically
/// (V2-D33), on a plain thread; a `local_tags_progress` event follows each file, and the
/// report names the files saved and, per failed file, a stable code. One job at a time
/// (a second call is refused with `busy`); a job waits for a running scan to end, and
/// scans wait for it. Refusals are `"<code>: <message>"`.
#[tauri::command]
pub async fn local_tags_write(
    app: AppHandle,
    state: State<'_, AppState>,
    job: String,
    edits: Vec<EditDto>,
) -> Result<LocalTagsReportDto, String> {
    let source = local_source(&state)?;
    let host = source.require_host()?;
    let claim = host
        .gate()
        .claim()
        .ok_or_else(|| "busy: another tag job is running".to_owned())?;
    let prepared = source
        .tag_editing()
        .prepare(job, edits)
        .map_err(tag_edit::Failure::into_error)?;
    let job_env = tag_job_env(&state, &source)?;
    let events = AppTagEvents {
        app,
        source: Arc::clone(&source),
    };
    on_plain_thread(move || {
        tag_edit::run_job(&job_env, source.tag_editing(), &events, claim, prepared)
    })
    .await
}

/// Puts the copy a failed write kept (`original_missing`) back under the original's
/// name, only while that name is still free, and records it. Refusals are
/// `"<code>: <message>"`: `not_restorable`, `original_exists`, `busy`.
#[tauri::command]
pub async fn local_tags_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    track: TrackRef,
) -> Result<RestoredDto, String> {
    let source = local_source(&state)?;
    let host = source.require_host()?;
    let claim = host
        .gate()
        .claim()
        .ok_or_else(|| "busy: another tag job is running".to_owned())?;
    let job_env = tag_job_env(&state, &source)?;
    let events = AppTagEvents {
        app,
        source: Arc::clone(&source),
    };
    on_plain_thread(move || {
        tag_edit::restore(&job_env, source.tag_editing(), &events, claim, &track)
    })
    .await?
    .map_err(tag_edit::Failure::into_error)
}

/// Tag health (V2-D40): what is wrong with the tags of the Local library, found in one pass
/// over the index and cached; the first call computes it. `issues` are the ones not ignored
/// (each with its one-click fix, when there is one, as the `edits` `local_tags_write`
/// takes), `hints` what may be right as it is, `ignored` the ones set aside, `count` the
/// issues shown. With Local off or not set
/// up the answer is empty. The result is recomputed after a scan that changed something
/// and after each tag job or restore, then `local_tag_health_changed {count}` is sent.
/// The pass writes no file. `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_tag_health(
    state: State<'_, AppState>,
) -> Result<crate::sources::tag_health::TagHealthDto, String> {
    crate::sources::tag_health::read(&state).await
}

/// The tags of local tracks as the index has them, for what a tag-health fix would replace:
/// no file is opened, unlike `local_tags_read`. A track that is not in the index is left out.
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_tags_indexed(
    state: State<'_, AppState>,
    refs: Vec<TrackRef>,
) -> Result<Vec<oxitide_local::health::FileTags>, String> {
    let source = local_source(&state)?;
    let index = tag_edit_env(&source)?.index;
    blocking(move || oxitide_local::health::tags_of(&index, &refs))
        .await?
        .map_err(|error| error.to_string())
}

/// Ignores one tag-health issue, stored in `library.db` with its kind and subject (so it is
/// backed up), and sends `local_tag_health_changed`. Ignoring twice is fine. `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_tag_health_ignore(
    state: State<'_, AppState>,
    subject: String,
    kind: String,
) -> Result<(), String> {
    crate::sources::tag_health::set_ignored(&state, subject, kind, true).await
}

/// Takes an issue off the ignored list. `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_tag_health_unignore(
    state: State<'_, AppState>,
    subject: String,
    kind: String,
) -> Result<(), String> {
    crate::sources::tag_health::set_ignored(&state, subject, kind, false).await
}

/// The local mixes on Home (V2-D15): the shelves the Local library and the play history earn
/// today, in Home's order (`recent`, `on_repeat`, `rediscover`, `never_played`, the decades,
/// the genres), then the mixes of the artists played most. Each carries its id, its kind,
/// the data its title is made of (the UI words it), its track count, up to four covers and
/// the artists most of it is by. Empty with Local off or not set up; a shelf
/// below its minimum is left out. Cached, recomputed after a scan that changed something
/// and after a finished play (`local_mixes_changed`). A play of a TIDAL track counts for
/// the library's own copy of the song, matched here. Reads only the index and the history. Allowlisted for the phone (a browse, like `library_*`).
#[tauri::command]
pub async fn local_mixes(
    state: State<'_, AppState>,
) -> Result<Vec<crate::mixes::MixShelfDto>, String> {
    crate::mixes::shelves(&state).await
}

/// One mix and a page of its tracks (`items`: the rows `library_tracks` returns, 1..=200 a
/// page). `order` is `"mix"` (the default: the day's order, the same until tomorrow) or
/// `"flow"` (the whole mix flow-ordered from its first analysed track, then paged; stable
/// across pages the same day). Also answers `similar:<track id>` and `flow:<band>`. An id
/// that is not a mix today is refused; a *Similar vibe* mix that cannot be made is an empty
/// page with a `reason`. Allowlisted for the phone.
#[tauri::command]
pub async fn local_mix(
    state: State<'_, AppState>,
    id: String,
    page: Page,
    order: Option<crate::mixes::MixOrder>,
) -> Result<crate::mixes::MixPageDto, String> {
    crate::mixes::page(&state, id, library_page(page), order.unwrap_or_default()).await
}

/// A local artist's *Artist mix*: the artist's tracks the user has played least first. An artist
/// with fewer than three tracks has an empty mix (`track_count` 0). A ref of another source
/// is refused. Allowlisted for the phone.
#[tauri::command]
pub async fn local_artist_mix(
    state: State<'_, AppState>,
    artist_ref: ArtistRef,
    page: Page,
) -> Result<crate::mixes::MixPageDto, String> {
    let id = crate::mixes::artist_mix_id(&artist_ref)?;
    crate::mixes::page(&state, id, library_page(page), crate::mixes::MixOrder::Mix).await
}

/// *Similar vibe* (V2-D15): the seed, then its nearest analysed tracks by the stored
/// analyses (at most 50, two per album, four per artist), flow-ordered from the seed. A
/// seed not analysed yet, or with too few close tracks, is an empty page with a `reason`
/// (`seed_not_analysed`, `analysis_off`, `too_few`); a seed no longer in the library is
/// refused. A ref of another source is refused. Reads only the index and its analyses;
/// nothing leaves the computer. Allowlisted for the phone.
#[tauri::command]
pub async fn local_similar_mix(
    state: State<'_, AppState>,
    track_ref: TrackRef,
    page: Page,
) -> Result<crate::mixes::MixPageDto, String> {
    let id = crate::mixes::similar_mix_id(&track_ref)?;
    crate::mixes::page(&state, id, library_page(page), crate::mixes::MixOrder::Mix).await
}

/// Home's sound shelves (V2-D15): *Similar vibe* from the recent listening and the flow
/// mixes (`calm`, `steady`, `lively`), with how many tracks are analysed and how many the
/// shelves need. Recomputed as the library is analysed. Allowlisted for the phone.
#[tauri::command]
pub async fn local_sound_mixes(
    state: State<'_, AppState>,
) -> Result<crate::mixes::SoundMixesDto, String> {
    crate::mixes::sound_shelves(&state).await
}

/// The hour (0 to 23, local time) the local mixes' day starts at; they reshuffle then. A
/// config writer: re-makes the shelves and sends `local_mixes_changed`. `NOT_EXPOSED`.
#[tauri::command]
pub fn local_mixes_day_start(state: State<'_, AppState>, hour: u32) -> Result<(), String> {
    crate::mixes::set_day_start(&state, hour)
}

/// The index and catalog the tag editor reads through.
fn tag_edit_env(source: &LocalSource) -> Result<tag_edit::Env, String> {
    let host = source.require_host()?;
    Ok(tag_edit::Env {
        index: host
            .index()
            .ok_or_else(|| "the local library's scan thread has stopped".to_owned())?,
        catalog: source.library().map_err(|error| error.to_string())?,
    })
}

fn tag_job_env(state: &AppState, source: &LocalSource) -> Result<JobEnv, String> {
    Ok(JobEnv {
        env: tag_edit_env(source)?,
        library: state.library().ok(),
        prefer_folder_art: source.prefer_folder_art(),
        policy: oxitide_local::tag_write::WritePolicy::default(),
    })
}

/// A tag job's events as the app sends them.
struct AppTagEvents {
    app: AppHandle,
    source: Arc<LocalSource>,
}

impl JobEvents for AppTagEvents {
    fn progress(&self, progress: &ProgressDto) {
        let _ = self.app.emit(LOCAL_TAGS_PROGRESS_EVENT, progress);
    }

    fn favorite_moved(&self, kind: &str, from: &str, to: &str) {
        let state = self.app.state::<AppState>();
        match kind {
            "album" => {
                if let (Ok(from), Ok(to)) = (AlbumRef::parse(from), AlbumRef::parse(to)) {
                    state.favorite_changed(FavoriteChange::album_ref(&from, false));
                    state.favorite_changed(FavoriteChange::album_ref(&to, true));
                }
            }
            "artist" => {
                if let (Ok(from), Ok(to)) = (ArtistRef::parse(from), ArtistRef::parse(to)) {
                    state.favorite_changed(FavoriteChange::artist_ref(&from, false));
                    state.favorite_changed(FavoriteChange::artist_ref(&to, true));
                }
            }
            _ => {}
        }
    }

    fn rescan(&self, root: &oxitide_local::volume::LibraryRoot) {
        if let Err(error) = self.source.scan_folder(root) {
            tracing::warn!("a folder of written files could not be queued for a scan: {error}");
        }
    }

    fn finished(&self) {
        crate::sources::local::announce(&self.app.state::<AppState>());
        // A job or a restore changed the index: tag health recomputes (V2-D40).
        self.source.index_changed();
    }
}

/// Every OxiTide playlist, the most recently changed first, with its entry count
/// (V2-D21). They live in `library.db`, whatever sources are enabled.
#[tauri::command]
pub async fn oxitide_playlists(state: State<'_, AppState>) -> Result<Vec<PlaylistDto>, String> {
    let library = state.library()?;
    playlists::list(&library).await
}

/// One OxiTide playlist and one page of its entries (V2-D21). The page is clamped like the
/// library reads' (1..=`LIBRARY_PAGE_MAX`). Each entry carries its snapshot, so a row shows
/// when its source is off or its track is gone. A ref that is not an `oxitide:` playlist, or
/// names none, is refused.
#[tauri::command]
pub async fn oxitide_playlist(
    state: State<'_, AppState>,
    id: PlaylistRef,
    page: Page,
) -> Result<PlaylistDetailDto, String> {
    let library = state.library()?;
    playlists::get(&library, &id, library_page(page)).await
}

/// Creates an OxiTide playlist (V2-D21). `items` become its entries in order ("Save queue
/// as playlist" passes the queue). The name is trimmed and 1..=200 characters, refused
/// otherwise; names need not be unique.
#[tauri::command]
pub async fn oxitide_playlist_create(
    state: State<'_, AppState>,
    name: String,
    description: String,
    items: Option<Vec<QueueItem>>,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::create(
        &library,
        &notify,
        &name,
        &description,
        items.unwrap_or_default(),
    )
    .await
}

/// Renames a playlist or changes its description; a part left out stays as it is.
#[tauri::command]
pub async fn oxitide_playlist_update(
    state: State<'_, AppState>,
    id: PlaylistRef,
    name: Option<String>,
    description: Option<String>,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::update(
        &library,
        &notify,
        &id,
        name.as_deref(),
        description.as_deref(),
    )
    .await
}

/// Moves a playlist to Recently deleted, where it stays 30 days (V2-D21, BK-D18). A
/// `playlist-delete` backup set is taken first, on a plain thread; if it cannot be taken
/// nothing is deleted. Answers the set's name.
#[tauri::command]
pub async fn oxitide_playlist_delete(
    state: State<'_, AppState>,
    id: PlaylistRef,
) -> Result<String, String> {
    let library = state.library()?;
    let layout = library_layout()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::delete(library, layout, &notify, &id).await
}

/// The playlists in Recently deleted, the latest deletion first (BK-D18). `NOT_EXPOSED`.
#[tauri::command]
pub async fn oxitide_playlists_deleted(
    state: State<'_, AppState>,
) -> Result<Vec<DeletedPlaylistDto>, String> {
    let library = state.library()?;
    playlists::deleted(&library).await
}

/// Brings a playlist back from Recently deleted, the same playlist with its tracks (BK-D18).
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn oxitide_playlist_undelete(
    state: State<'_, AppState>,
    id: PlaylistRef,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::undelete(&library, &notify, &id).await
}

/// Removes a playlist in Recently deleted for good (BK-D18). A live playlist is refused.
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn oxitide_playlist_delete_for_good(
    state: State<'_, AppState>,
    id: PlaylistRef,
) -> Result<(), String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::delete_for_good(&library, &notify, &id).await
}

/// Adds `items` to a playlist at `position` (the end when left out); the entries from
/// there on move down.
#[tauri::command]
pub async fn oxitide_playlist_add(
    state: State<'_, AppState>,
    id: PlaylistRef,
    items: Vec<QueueItem>,
    position: Option<u32>,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::add(&library, &notify, &id, items, position).await
}

/// Removes the entries at `positions` and renumbers the rest. A position that is not in the
/// playlist refuses the whole call.
#[tauri::command]
pub async fn oxitide_playlist_remove(
    state: State<'_, AppState>,
    id: PlaylistRef,
    positions: Vec<u32>,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::remove(&library, &notify, &id, positions).await
}

/// Moves the entry at `from` so that it ends at `to`; the entries between shift by one.
#[tauri::command]
pub async fn oxitide_playlist_move(
    state: State<'_, AppState>,
    id: PlaylistRef,
    from: u32,
    to: u32,
) -> Result<PlaylistDto, String> {
    let library = state.library()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    playlists::move_entry(&library, &notify, &id, from, to).await
}

/// Exports an OxiTide playlist as an M3U8 file (V2-D22). The *Save as* dialog runs from
/// Rust, so the webview never names a path; the file is written atomically, to the path
/// the user chose and nowhere else. `None` when the dialog is cancelled. The report names
/// the file (not its folder) and how many entries became paths and how many comments.
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn oxitide_playlist_export(
    app: AppHandle,
    state: State<'_, AppState>,
    id: PlaylistRef,
) -> Result<Option<ExportReportDto>, String> {
    let library = state.library()?;
    let files = NativePlaylistFiles(app);
    playlist_transfer::export(state.sources.local(), &library, &files, &id).await
}

/// Imports an M3U8 file as a new OxiTide playlist (V2-D22). The *Open* dialog runs from
/// Rust. Paths are matched to local tracks by location, then by audio key; an
/// `m3u-import` backup set is taken first on a plain thread, and a refused backup creates
/// nothing. `None` when the dialog is cancelled. The misses go to the UI only: they name
/// the user's files, so they are never logged. `NOT_EXPOSED`.
#[tauri::command]
pub async fn oxitide_playlist_import(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<ImportReportDto>, String> {
    let source = local_source(&state)?;
    let library = state.library()?;
    let layout = library_layout()?;
    let notify = |id: Option<&PlaylistRef>| state.playlists_changed(id);
    let files = NativePlaylistFiles(app);
    playlist_transfer::import(&source, &library, &layout, &notify, &files).await
}

/// The notices the start shows and Settings re-reads (V2-D31, V2-D36). Memory only:
/// no file is read, so it answers at once.
#[tauri::command]
pub fn get_notices(state: State<'_, AppState>) -> NoticesDto {
    admin::notices(&state)
}

/// The folder layout of `library.db` and its backup sets, or why there is none.
fn library_layout() -> Result<crate::library::Layout, String> {
    crate::library::app_layout().ok_or_else(|| "no data folder is available".to_owned())
}

/// Accepts the `library.db` warning (V2-D31): its marker goes, and the notice stays
/// hidden for this session. Runs on a plain thread.
#[tauri::command]
pub async fn library_dismiss_warning(state: State<'_, AppState>) -> Result<(), String> {
    let layout = library_layout()?;
    on_plain_thread(move || admin::dismiss(&layout)).await??;
    state.dismiss_library_notice();
    Ok(())
}

/// The Backups section (BK-D13 to BK-D17): every set, newest first, each with whether it
/// restores and whether it can be deleted. Runs on a plain thread, like every backup
/// command here.
#[tauri::command]
pub async fn library_backups() -> Result<BackupsDto, String> {
    let layout = library_layout()?;
    on_plain_thread(move || admin::backups(&layout)).await
}

/// *Back up now* (BK-D13): a set that stays until the user deletes it. Answers its name.
#[tauri::command]
pub async fn library_backup_now(app: AppHandle) -> Result<String, String> {
    let layout = library_layout()?;
    on_plain_thread(move || {
        admin::back_up_now(
            &app.state::<AppState>(),
            &layout,
            std::time::SystemTime::now(),
        )
    })
    .await?
}

/// Shows a backup set in the file manager, or opens the backups folder without one.
#[tauri::command]
pub async fn library_backup_folder(app: AppHandle, set: Option<String>) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let layout = library_layout()?;
    on_plain_thread(move || match set {
        Some(set) => app
            .opener()
            .reveal_item_in_dir(admin::set_folder(&layout, &set)?)
            .map_err(|error| error.to_string()),
        None => {
            std::fs::create_dir_all(&layout.backups).map_err(|error| error.to_string())?;
            app.opener()
                .open_path(layout.backups.display().to_string(), None::<&str>)
                .map_err(|error| error.to_string())
        }
    })
    .await?
}

/// What deleting a set would lose, for the confirmation (BK-D16).
#[tauri::command]
pub async fn library_backup_delete_plan(
    app: AppHandle,
    set: String,
) -> Result<DeletePlanDto, String> {
    let layout = library_layout()?;
    on_plain_thread(move || admin::delete_plan(&app.state::<AppState>(), &layout, &set)).await?
}

/// Deletes a backup set for good. A locked one is refused (BK-D15).
#[tauri::command]
pub async fn library_backup_delete(set: String) -> Result<(), String> {
    let layout = library_layout()?;
    on_plain_thread(move || admin::delete_set(&layout, &set)).await?
}

/// What bringing back each part of a set, or of the 1.x copy, would do now (BK-D7,
/// BK-D12). Changes nothing.
#[tauri::command]
pub async fn library_restore_plan(
    app: AppHandle,
    origin: Origin,
) -> Result<RestorePlanDto, String> {
    let layout = library_layout()?;
    on_plain_thread(move || {
        let root = crate::config::data_root();
        admin::restore_plan(&app.state::<AppState>(), &layout, root.as_deref(), &origin)
    })
    .await?
}

/// Brings back the parts `choice` names, after a backup of the data as it is (BK-D8,
/// BK-D11). Playlists, favorites and plays are added while the app runs; the queue,
/// settings and sources are replaced, and then the app restarts and the call does not
/// answer.
#[tauri::command]
pub async fn library_restore_parts(
    app: AppHandle,
    origin: Origin,
    choice: Choice,
) -> Result<(), String> {
    let layout = library_layout()?;
    on_plain_thread(move || {
        let state = app.state::<AppState>();
        let root = crate::config::data_root();
        let report = admin::restore_parts_on_thread(
            &state,
            &layout,
            root.as_deref(),
            &origin,
            &choice,
            std::time::SystemTime::now(),
            &app,
        )
        // A later step can fail once playlists are back: the lists read again either way.
        .inspect_err(|_| state.playlists_changed(None))?;
        if !report.playlists.is_empty() {
            state.playlists_changed(None);
        }
        for (kind, reference) in &report.favorites {
            let target = serde_json::json!({ "kind": kind, "ref": reference });
            if let Ok(target) = serde_json::from_value::<FavoriteTarget>(target) {
                state.favorite_changed(target.change(true));
            }
        }
        Ok(())
    })
    .await?
}

/// Puts everything back as it was in a set, and restarts the app (V2-D31, BK-D9). The
/// restore runs on a plain thread, and the restart is taken from there, so the call
/// answers only when the restart did not happen. Its pre-restore set is taken first.
#[tauri::command]
pub async fn library_restore(app: AppHandle, set: String) -> Result<(), String> {
    let layout = library_layout()?;
    let handle = app.clone();
    on_plain_thread(move || {
        let state = handle.state::<AppState>();
        admin::restore_on_thread(
            &state,
            &layout,
            &set,
            std::time::SystemTime::now(),
            admin::RESTORE_WAIT,
            &handle,
        )
    })
    .await?
    .map(drop)
}

fn data_root() -> Result<std::path::PathBuf, String> {
    crate::config::data_root().ok_or_else(|| "no data folder is available".to_owned())
}

/// The copies of the 1.x data and the 2.0 data set aside by going back (BK-D14), newest
/// first.
#[tauri::command]
pub async fn earlier_data() -> Result<Vec<EarlierDto>, String> {
    let root = data_root()?;
    on_plain_thread(move || earlier::list(&root)).await
}

/// Shows a folder of earlier data in the file manager.
#[tauri::command]
pub async fn earlier_data_folder(app: AppHandle, name: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let folder = earlier::folder(&data_root()?, &name).map_err(|error| error.to_string())?;
    app.opener()
        .reveal_item_in_dir(folder)
        .map_err(|error| error.to_string())
}

/// Deletes a folder of earlier data for good (BK-D16). Only one [`earlier_data`] lists.
#[tauri::command]
pub async fn earlier_data_delete(name: String) -> Result<(), String> {
    let root = data_root()?;
    on_plain_thread(move || {
        let moved = earlier::move_finished(&root);
        earlier::delete(&root, &name, moved).map_err(|error| error.to_string())
    })
    .await?
}
/// Whether a folder image is preferred over an embedded cover (V2-D30). The setting is
/// saved to `[local]`, and a scan of every folder is queued to apply it: the scan
/// chooses the art of the files it already holds again, reading only their covers.
/// A config writer.
#[tauri::command]
pub fn local_prefer_folder_art(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    write_prefer_folder_art(&state, on, |config| config.save())
}

fn write_prefer_folder_art(
    state: &AppState,
    on: bool,
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let mut config = state.config();
    config.local.prefer_folder_art = on;
    save(&config)?;
    state.set_config(config);
    if let Some(local) = state.sources.local() {
        local.set_prefer_folder_art(on);
        // Before the library opens there is no scan host; the first scan applies it.
        if let Err(error) = local.rescan_all() {
            tracing::debug!("the folder art setting waits for the first scan: {error}");
        }
    }
    Ok(())
}

/// *Artist pictures from TIDAL* (V2-D44). Saved to `[local] fetch_artist_pictures`; the
/// looked-up pictures job is woken, and on its next pass it looks pictures up (on) or
/// forgets the ones TIDAL gave (off). A config writer. `NOT_EXPOSED`.
#[tauri::command]
pub fn local_fetch_artist_pictures(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    write_fetch_setting(
        &state,
        |local| &mut local.fetch_artist_pictures,
        on,
        |config| config.save(),
    )
}

/// *Missing covers from MusicBrainz* (V2-D44). Saved to `[local] fetch_missing_covers`;
/// like [`local_fetch_artist_pictures`], for the covers of albums whose files have none.
/// A config writer. `NOT_EXPOSED`.
#[tauri::command]
pub fn local_fetch_missing_covers(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    write_fetch_setting(
        &state,
        |local| &mut local.fetch_missing_covers,
        on,
        |config| config.save(),
    )
}

fn write_fetch_setting(
    state: &AppState,
    field: impl FnOnce(&mut crate::config::LocalConfig) -> &mut bool,
    on: bool,
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let mut config = state.config();
    *field(&mut config.local) = on;
    save(&config)?;
    state.set_config(config);
    if let Some(local) = state.sources.local() {
        local.wake_fetcher();
    }
    Ok(())
}

/// The Local analysis's progress and state (V2-D28): how many tracks are analysed, failed
/// and in the library, whether one is being analysed, and why not. Memory only.
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn local_analysis_status(
    state: State<'_, AppState>,
) -> Result<crate::analysis::AnalysisStatus, String> {
    Ok(crate::analysis::status(&state))
}

/// *Analyse library* (V2-D28). Off stops the job (the file in flight is abandoned); the
/// stored analyses stay and AutoMix keeps using them. A config writer.
#[tauri::command]
pub fn local_analysis(state: State<'_, AppState>, on: bool) -> Result<(), String> {
    write_analysis(&state, |local| local.analysis = on, |config| config.save())
}

/// *Pause analysis while playing* (V2-D28). A config writer.
#[tauri::command]
pub fn local_analysis_pause_while_playing(
    state: State<'_, AppState>,
    on: bool,
) -> Result<(), String> {
    write_analysis(
        &state,
        |local| local.analysis_pause_while_playing = on,
        |config| config.save(),
    )
}

/// *Tracks analysed at once* while nothing plays (1, 2 or 4; another value is stored as
/// the offered one below it). A config writer; the job reads it when it next picks.
#[tauri::command]
pub fn local_analysis_tracks_at_once(state: State<'_, AppState>, count: u32) -> Result<(), String> {
    write_analysis(
        &state,
        |local| local.set_tracks_at_once(count),
        |config| config.save(),
    )
}

/// Saves one analysis setting and tells the job, which reads the config when it decides.
fn write_analysis(
    state: &AppState,
    change: impl FnOnce(&mut crate::config::LocalConfig),
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let mut config = state.config();
    change(&mut config.local);
    save(&config)?;
    state.set_config(config);
    if let Some(analysis) = state
        .sources
        .local()
        .as_deref()
        .and_then(LocalSource::analysis)
    {
        analysis.wake();
    }
    Ok(())
}

/// What removing a source touched in `library.db` (V2-D38).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemovedSourceDto {
    pub key: String,
    /// Favorites deleted from `library.db`; only with `also_delete_data`.
    pub favorites: u64,
    /// Playlist entries deleted from `library.db`; only with `also_delete_data`.
    pub playlist_entries: u64,
    /// The backup set taken before anything was deleted, when one was.
    pub set: Option<String>,
}

/// How long removing Local waits for the reads that hold its catalog.
const LOCAL_RELEASE_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Removes a source (V2-D38). It is disabled, and what only it holds goes: TIDAL signs
/// out, as sign-out does, and keeps its quality and content settings; Local stops its
/// scan, releases `local.db`, deletes it, and forgets its folders. Its favorites and
/// playlist entries stay in `library.db` (where they show as unavailable) unless
/// `also_delete_data`, which takes a `source-remove` backup set first and then deletes
/// them in one transaction. The last enabled source cannot be removed.
///
/// The steps run in an order a failure cannot strand. Whatever can fail on a file in use
/// comes before the config write, so a failure leaves the source configured.
#[tauri::command]
pub async fn remove_source(
    app: AppHandle,
    state: State<'_, AppState>,
    key: String,
    also_delete_data: bool,
) -> Result<RemovedSourceDto, String> {
    plan_removal(&state, &key)?;
    let is_local = key == oxitide_local::audio_key::LOCAL_SOURCE_KEY;
    if is_local {
        local_source(&state)?.removal_ready()?;
    }
    if also_delete_data {
        state.library()?;
    }

    // The backup set, then the source's own state: sign-out, or the index's release and
    // the file's deletion. All of it blocks on the disk, so it runs on a plain thread.
    let handle = app.clone();
    let storage_key = key.clone();
    let set = on_plain_thread(move || -> Result<Option<String>, String> {
        let state = handle.state::<AppState>();
        let set = if also_delete_data {
            Some(admin::source_removal_set()?)
        } else {
            None
        };
        if storage_key == crate::sources::TIDAL_KEY {
            sign_out(&state, saved_session_path().as_deref())?;
        } else {
            let database = crate::sources::local::database_path()
                .ok_or_else(|| "no data folder is available for local.db".to_owned())?;
            release_local(&state, &database)?;
        }
        Ok(set)
    })
    .await??;

    let commit_key = key.clone();
    on_main_thread(&app, move |app| {
        let state = app.state::<AppState>();
        commit_removal(&state, &commit_key, |config| config.save())
    })
    .await?;

    let rows = if also_delete_data {
        let handle = app.clone();
        let removed = key.clone();
        on_plain_thread(move || {
            let state = handle.state::<AppState>();
            let library = state.library()?;
            crate::library::favorites::remove_source_rows(&library, &removed)
        })
        .await??
    } else {
        crate::library::favorites::SourceRows::default()
    };
    if rows.playlist_entries > 0 {
        state.playlists_changed(None);
    }
    if is_local {
        // Local's index and (with its data) the ignores are gone: nothing is left to fix.
        if let Some(local) = state.sources.local() {
            on_plain_thread(move || {
                if let Some(health) = local.health() {
                    health.clear();
                }
                if let Some(mixes) = local.mixes() {
                    mixes.clear();
                }
            })
            .await?;
        }
    }
    Ok(RemovedSourceDto {
        key,
        favorites: rows.favorites,
        playlist_entries: rows.playlist_entries,
        set,
    })
}

/// Refuses a removal before anything changes: an unknown key, or the last enabled
/// source (the registry decides both).
fn plan_removal(state: &AppState, key: &str) -> Result<(), String> {
    let config = state.config();
    state
        .sources
        .enable(&config.sources, key, false)
        .map(drop)
        .map_err(|error| error.to_string())
}

/// Stops Local's scan, releases `local.db` and deletes it (V2-D38). The folders stay in
/// memory and in the config until `commit_removal`. Blocking: plain thread.
fn release_local(state: &AppState, database: &std::path::Path) -> Result<(), String> {
    let local = local_source(state)?;
    local.stop_and_release(LOCAL_RELEASE_WAIT)?;
    crate::sources::local::delete_index_files(database)
}

/// Writes the removal into the config: the source is disabled, and Local's folders are
/// forgotten. The registry decides again, so a change made meanwhile still refuses the
/// last enabled source. A config writer, so it runs on the main thread.
fn commit_removal(
    state: &AppState,
    key: &str,
    save: impl FnOnce(&Config) -> Result<(), String>,
) -> Result<(), String> {
    let mut config = state.config();
    config.sources = state
        .sources
        .enable(&config.sources, key, false)
        .map_err(|error| error.to_string())?;
    let is_local = key == oxitide_local::audio_key::LOCAL_SOURCE_KEY;
    if is_local {
        config.local.roots.clear();
    }
    save(&config)?;
    let changed = state.set_config(config);
    state.sources_changed(changed);
    if is_local {
        if let Some(local) = state.sources.local() {
            local.set_roots(Vec::new());
        }
        crate::sources::local::announce(state);
    }
    Ok(())
}

/// The largest search result count a source is asked for (the `Page` rule).
const SEARCH_LIMIT_MAX: u32 = 50;

/// The one `limit` clamp: every generic search calls it before a source does.
fn search_limit(limit: u32) -> u32 {
    limit.clamp(1, SEARCH_LIMIT_MAX)
}

/// One source's search, in the `search_top` answer (V2-D26).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceHits {
    pub source: SourceKey,
    pub hits: SearchHits,
}

/// A favorite toggle from a shared surface (V2-D26). The ref names both the
/// item and the source whose `Favorites` handles it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FavoriteTarget {
    Track {
        #[serde(rename = "ref")]
        reference: TrackRef,
    },
    Album {
        #[serde(rename = "ref")]
        reference: AlbumRef,
    },
    Artist {
        #[serde(rename = "ref")]
        reference: ArtistRef,
    },
}

impl FavoriteTarget {
    fn source(&self) -> &str {
        match self {
            Self::Track { reference } => reference.source(),
            Self::Album { reference } => reference.source(),
            Self::Artist { reference } => reference.source(),
        }
    }

    /// The `favorite_changed` payload for this target.
    fn change(&self, favorite: bool) -> FavoriteChange {
        match self {
            Self::Track { reference } => FavoriteChange::track_ref(reference, favorite),
            Self::Album { reference } => FavoriteChange::album_ref(reference, favorite),
            Self::Artist { reference } => FavoriteChange::artist_ref(reference, favorite),
        }
    }
}

/// A source call that failed, with the source that failed it: every generic
/// command hands it to `AppState::source_failed`, so a TIDAL session that
/// expired is noticed whichever command met it.
#[derive(Debug, Clone, PartialEq)]
struct SourceFailure {
    source: String,
    error: SourceError,
}

/// Why a generic command got no answer: the registry refused the call
/// (unknown, disabled, or without the capability), or the source failed.
#[derive(Debug, Clone, PartialEq)]
enum SourceCallError {
    Refused(String),
    Failed(SourceFailure),
}

impl std::fmt::Display for SourceCallError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refused(message) => formatter.write_str(message),
            Self::Failed(failure) => write!(formatter, "{}", failure.error),
        }
    }
}

/// A generic command's error string; a source failure goes through
/// `AppState::source_failed` on the way.
fn call_failed(state: &AppState, error: SourceCallError) -> String {
    match error {
        SourceCallError::Refused(message) => message,
        SourceCallError::Failed(failure) => state.source_failed(&failure.source, failure.error),
    }
}

/// Batch summaries across sources (V2-D25): refs grouped by source, one
/// `metadata()` call per group, the answers back in input order.
#[tauri::command]
pub async fn get_track_summaries(
    state: State<'_, AppState>,
    refs: Vec<TrackRef>,
) -> Result<Vec<Option<TrackSummary>>, String> {
    summaries_by_source(&state.sources, &refs)
        .await
        .map_err(|failure| state.source_failed(&failure.source, failure.error))
}

async fn summaries_by_source(
    registry: &SourceRegistry,
    refs: &[TrackRef],
) -> Result<Vec<Option<TrackSummary>>, SourceFailure> {
    // First-seen source order; each group remembers its input slots so the
    // answers can be put back where they came from.
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for (index, track) in refs.iter().enumerate() {
        match groups
            .iter_mut()
            .find(|(source, _)| *source == track.source())
        {
            Some((_, indices)) => indices.push(index),
            None => groups.push((track.source(), vec![index])),
        }
    }

    let mut summaries: Vec<Option<TrackSummary>> = vec![None; refs.len()];
    for (source_key, indices) in groups {
        // `lookup` clones the handle and releases the lock before the source
        // runs. An unknown or disabled source leaves its refs as `None`.
        let Some((source, enabled)) = registry.lookup(source_key) else {
            continue;
        };
        if !enabled {
            continue;
        }
        let group: Vec<TrackRef> = indices.iter().map(|&index| refs[index].clone()).collect();
        let answers = source
            .metadata()
            .track_summaries(&group)
            .await
            .map_err(|error| SourceFailure {
                source: source_key.to_string(),
                error,
            })?;
        for (index, answer) in indices.into_iter().zip(answers) {
            summaries[index] = answer;
        }
    }
    Ok(summaries)
}

/// One named source's search (V2-D11 / V2-D26).
#[tauri::command]
pub async fn search_source(
    state: State<'_, AppState>,
    source: SourceKey,
    query: String,
    limit: u32,
) -> Result<SearchHits, String> {
    search_one_source(&state.sources, &source, &query, limit)
        .await
        .map_err(|error| call_failed(&state, error))
}

/// Calls the named source whatever its state: this is the source's own search
/// tab, which shows that source's "Sign in" when it is signed out (V2-D36).
async fn search_one_source(
    registry: &SourceRegistry,
    key: &SourceKey,
    query: &str,
    limit: u32,
) -> Result<SearchHits, SourceCallError> {
    let Some((source, enabled)) = registry.lookup(key.as_str()) else {
        return Err(SourceCallError::Refused(format!("unknown source: {key}")));
    };
    if !enabled {
        return Err(SourceCallError::Refused(format!(
            "source {:?} is disabled",
            key.as_str()
        )));
    }
    let Some(search) = source.as_search() else {
        return Err(SourceCallError::Refused(format!(
            "source {:?} has no search",
            key.as_str()
        )));
    };
    search
        .search(query, search_limit(limit))
        .await
        .map_err(|error| {
            SourceCallError::Failed(SourceFailure {
                source: key.as_str().to_string(),
                error,
            })
        })
}

/// The best few hits from every enabled source with search (V2-D11): one
/// entry per source in registry order, run concurrently, a failing source left
/// out so it never hides the others (V2-D2).
#[tauri::command]
pub async fn search_top(
    state: State<'_, AppState>,
    query: String,
    limit: u32,
) -> Result<Vec<SourceHits>, String> {
    let (hits, failures) = search_all_sources(&state.sources, &query, limit).await;
    for failure in failures {
        let message = state.source_failed(&failure.source, failure.error);
        tracing::warn!("source {} search failed: {message}", failure.source);
    }
    Ok(hits)
}

/// Searches every enabled source that has search and can answer now. A source
/// that is signed out, offline-only or otherwise not ready is not asked: Top
/// leaves it out quietly, and its own tab says why (V2-D36).
async fn search_all_sources(
    registry: &SourceRegistry,
    query: &str,
    limit: u32,
) -> (Vec<SourceHits>, Vec<SourceFailure>) {
    let limit = search_limit(limit);
    let mut sources: Vec<(SourceKey, Arc<dyn Source>)> = Vec::new();
    for key in registry.keys() {
        if let Some((source, enabled)) = registry.lookup(key.as_str()) {
            let can_answer = matches!(
                source.status().state,
                SourceState::Ready | SourceState::Offline
            );
            if enabled && can_answer && source.as_search().is_some() {
                sources.push((key, source));
            }
        }
    }

    // `join_all` polls every source at once and keeps the input order.
    let searches = sources.into_iter().map(|(key, source)| async move {
        let search = source.as_search()?;
        Some(match search.search(query, limit).await {
            Ok(hits) => Ok(SourceHits { source: key, hits }),
            Err(error) => Err(SourceFailure {
                source: key.as_str().to_string(),
                error,
            }),
        })
    });
    let mut hits = Vec::new();
    let mut failures = Vec::new();
    for answer in futures_util::future::join_all(searches)
        .await
        .into_iter()
        .flatten()
    {
        match answer {
            Ok(source_hits) => hits.push(source_hits),
            Err(failure) => failures.push(failure),
        }
    }
    (hits, failures)
}

/// Set or clear one favorite through the ref's source (V2-D12 / V2-D26).
#[tauri::command]
pub async fn set_favorite(
    state: State<'_, AppState>,
    item: FavoriteTarget,
    favorite: bool,
) -> Result<(), String> {
    write_favorite(&state.sources, &item, favorite)
        .await
        .map_err(|error| call_failed(&state, error))?;
    favorite_written(&state, item.change(favorite));
    Ok(())
}

async fn write_favorite(
    registry: &SourceRegistry,
    target: &FavoriteTarget,
    favorite: bool,
) -> Result<(), SourceCallError> {
    let key = target.source();
    let Some((source, enabled)) = registry.lookup(key) else {
        return Err(SourceCallError::Refused(format!("unknown source: {key}")));
    };
    if !enabled {
        return Err(SourceCallError::Refused(format!(
            "source {key:?} is disabled"
        )));
    }
    let Some(favorites) = source.as_favorites() else {
        return Err(SourceCallError::Refused(format!(
            "source {key:?} has no favorites"
        )));
    };
    match target {
        FavoriteTarget::Track { reference } => favorites.set_track(reference, favorite).await,
        FavoriteTarget::Album { reference } => favorites.set_album(reference, favorite).await,
        FavoriteTarget::Artist { reference } => favorites.set_artist(reference, favorite).await,
    }
    .map_err(|error| {
        SourceCallError::Failed(SourceFailure {
            source: key.to_string(),
            error,
        })
    })
}

/// The one place a successful favorite write is announced: the desktop event
/// and the phones' SSE (`AppState::favorite_changed`). Both the TIDAL-only
/// setters and the generic `set_favorite` end here.
fn favorite_written(state: &AppState, change: FavoriteChange) {
    state.favorite_changed(change);
}

/// One source's favorites as refs (V2-D12 / V2-D26): the whole set, as the source
/// holds it. An unknown, disabled or favorites-less source is refused by name.
#[tauri::command]
pub async fn get_favorite_refs(
    state: State<'_, AppState>,
    source: SourceKey,
) -> Result<FavoriteRefs, String> {
    favorite_refs_of(&state.sources, &source)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn favorite_refs_of(
    registry: &SourceRegistry,
    key: &SourceKey,
) -> Result<FavoriteRefs, SourceCallError> {
    let Some((source, enabled)) = registry.lookup(key.as_str()) else {
        return Err(SourceCallError::Refused(format!("unknown source: {key}")));
    };
    if !enabled {
        return Err(SourceCallError::Refused(format!(
            "source {:?} is disabled",
            key.as_str()
        )));
    }
    let Some(favorites) = source.as_favorites() else {
        return Err(SourceCallError::Refused(format!(
            "source {:?} has no favorites",
            key.as_str()
        )));
    };
    favorites.favorite_refs().await.map_err(|error| {
        SourceCallError::Failed(SourceFailure {
            source: key.as_str().to_string(),
            error,
        })
    })
}

/// The largest page a library read answers (V2-D41). A table pages through
/// 10k+ rows, so a larger `limit` is clamped to this, never refused.
pub const LIBRARY_PAGE_MAX: u32 = 200;

/// The longest filter text a library read takes, in characters: a track's
/// filter and an album's genre. The search box's bound, so the phone and the
/// desktop bound alike; a longer text is refused, not cut short.
pub const LIBRARY_TEXT_MAX_CHARS: usize = 200;

/// The most genres a library read takes at once.
pub const LIBRARY_GENRES_MAX: usize = 20;

/// The longest folder id a library read takes, in bytes. An id is the hex form
/// of a root and a folder path (two characters per byte, `oxitide-local`'s
/// folder ids), so a path at Windows' 260-character limit takes about 1.2 KB
/// and the bound leaves room past it.
pub const LIBRARY_FOLDER_ID_MAX_BYTES: usize = 8192;

/// The one clamp of a library page's `limit` (1..=`LIBRARY_PAGE_MAX`). The
/// library commands and the phone parser both call it, so both answer the same
/// page.
pub fn library_page(page: Page) -> Page {
    Page {
        offset: page.offset,
        limit: page.limit.clamp(1, LIBRARY_PAGE_MAX),
    }
}

/// Refuses filter text past `LIBRARY_TEXT_MAX_CHARS`, naming the field.
fn library_text(field: &str, text: &str) -> Result<(), String> {
    if text.chars().count() > LIBRARY_TEXT_MAX_CHARS {
        return Err(format!(
            "{field} must be at most {LIBRARY_TEXT_MAX_CHARS} characters"
        ));
    }
    Ok(())
}

/// Bounds an album query before a source sees it: the page is clamped, and too
/// many genres or one past `LIBRARY_TEXT_MAX_CHARS` are refused.
pub fn bounded_album_query(mut query: AlbumQuery) -> Result<AlbumQuery, String> {
    library_genre_names(&query.genres)?;
    query.page = library_page(query.page);
    Ok(query)
}

/// Bounds an artist query as an album query is bounded.
pub fn bounded_artist_query(mut query: ArtistQuery) -> Result<ArtistQuery, String> {
    library_genre_names(&query.genres)?;
    query.page = library_page(query.page);
    Ok(query)
}

/// Bounds a track query: the page is clamped, and a filter or a genre past
/// `LIBRARY_TEXT_MAX_CHARS` is refused.
pub fn bounded_track_query(mut query: TrackQuery) -> Result<TrackQuery, String> {
    if let Some(filter) = &query.filter {
        library_text("filter", filter)?;
    }
    library_genre_names(&query.genres)?;
    query.page = library_page(query.page);
    Ok(query)
}

/// Refuses more genres than `LIBRARY_GENRES_MAX`, and one past `LIBRARY_TEXT_MAX_CHARS`.
fn library_genre_names(genres: &[String]) -> Result<(), String> {
    if genres.len() > LIBRARY_GENRES_MAX {
        return Err(format!("at most {LIBRARY_GENRES_MAX} genres at once"));
    }
    genres
        .iter()
        .try_for_each(|genre| library_text("genre", genre))
}

/// Refuses a folder id past `LIBRARY_FOLDER_ID_MAX_BYTES`. `None` (the roots)
/// passes.
pub fn bounded_folder_id(id: Option<String>) -> Result<Option<String>, String> {
    if id
        .as_ref()
        .is_some_and(|id| id.len() > LIBRARY_FOLDER_ID_MAX_BYTES)
    {
        return Err(format!(
            "folder id must be at most {LIBRARY_FOLDER_ID_MAX_BYTES} bytes"
        ));
    }
    Ok(id)
}

/// The named source if it is enabled, from one registry lookup. The handle is
/// cloned out, so the read runs with the registry lock released.
fn enabled_source(
    registry: &SourceRegistry,
    key: &str,
) -> Result<Arc<dyn Source>, SourceCallError> {
    let Some((source, enabled)) = registry.lookup(key) else {
        return Err(SourceCallError::Refused(format!("unknown source: {key}")));
    };
    if !enabled {
        return Err(SourceCallError::Refused(format!(
            "source {key:?} is disabled"
        )));
    }
    Ok(source)
}

/// The source's generic library (V2-D25); a source without one is refused by
/// name.
fn library_of<'a>(source: &'a dyn Source, key: &str) -> Result<&'a dyn Library, SourceCallError> {
    source
        .as_library()
        .ok_or_else(|| SourceCallError::Refused(format!("source {key:?} has no library")))
}

/// A library read's source failure, with the source that failed it.
fn library_failed(source: &str, error: SourceError) -> SourceCallError {
    SourceCallError::Failed(SourceFailure {
        source: source.to_string(),
        error,
    })
}

/// One page of a source's albums, in the album grid's order (V2-D41). An
/// unknown, disabled or library-less source is refused by name.
#[tauri::command]
pub async fn library_albums(
    state: State<'_, AppState>,
    source: SourceKey,
    query: AlbumQuery,
) -> Result<Paged<AlbumSummary>, String> {
    albums_of(&state.sources, &source, query)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn albums_of(
    registry: &SourceRegistry,
    key: &SourceKey,
    query: AlbumQuery,
) -> Result<Paged<AlbumSummary>, SourceCallError> {
    let source = enabled_source(registry, key.as_str())?;
    let library = library_of(&*source, key.as_str())?;
    let query = bounded_album_query(query).map_err(SourceCallError::Refused)?;
    library
        .albums(&query)
        .await
        .map_err(|error| library_failed(key.as_str(), error))
}

/// One page of a source's artists (V2-D41). `include_track_artists` adds the
/// featured and track-only artists to the album-artist list.
#[tauri::command]
pub async fn library_artists(
    state: State<'_, AppState>,
    source: SourceKey,
    query: ArtistQuery,
) -> Result<Paged<ArtistSummary>, String> {
    artists_of(&state.sources, &source, query)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn artists_of(
    registry: &SourceRegistry,
    key: &SourceKey,
    query: ArtistQuery,
) -> Result<Paged<ArtistSummary>, SourceCallError> {
    let source = enabled_source(registry, key.as_str())?;
    let library = library_of(&*source, key.as_str())?;
    let query = bounded_artist_query(query).map_err(SourceCallError::Refused)?;
    library
        .artists(&query)
        .await
        .map_err(|error| library_failed(key.as_str(), error))
}

/// One page of a source's tracks, for the track table (V2-D41). Given filters
/// combine: a track matches each one that is set.
#[tauri::command]
pub async fn library_tracks(
    state: State<'_, AppState>,
    source: SourceKey,
    query: TrackQuery,
) -> Result<Paged<TrackSummary>, String> {
    tracks_of(&state.sources, &source, query)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn tracks_of(
    registry: &SourceRegistry,
    key: &SourceKey,
    query: TrackQuery,
) -> Result<Paged<TrackSummary>, SourceCallError> {
    let source = enabled_source(registry, key.as_str())?;
    let library = library_of(&*source, key.as_str())?;
    let query = bounded_track_query(query).map_err(SourceCallError::Refused)?;
    library
        .tracks(&query)
        .await
        .map_err(|error| library_failed(key.as_str(), error))
}

/// The genres of a source's library, for the genre filters (V2-D41), each with its number of
/// tracks, albums and artists; with `within`, those of the tracks that have all of these.
#[tauri::command]
pub async fn library_genres(
    state: State<'_, AppState>,
    source: SourceKey,
    within: Option<Vec<String>>,
) -> Result<Vec<GenreHit>, String> {
    genres_of(&state.sources, &source, &within.unwrap_or_default())
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn genres_of(
    registry: &SourceRegistry,
    key: &SourceKey,
    within: &[String],
) -> Result<Vec<GenreHit>, SourceCallError> {
    let source = enabled_source(registry, key.as_str())?;
    let library = library_of(&*source, key.as_str())?;
    library_genre_names(within).map_err(SourceCallError::Refused)?;
    library
        .genres(within)
        .await
        .map_err(|error| library_failed(key.as_str(), error))
}

/// One page of a folder's entries (V2-D41). `id` `None` lists the source's
/// roots; a folder id is opaque and names what its source issued it.
#[tauri::command]
pub async fn library_folder(
    state: State<'_, AppState>,
    source: SourceKey,
    id: Option<String>,
    page: Page,
) -> Result<Paged<FolderEntry>, String> {
    folder_of(&state.sources, &source, id, page)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn folder_of(
    registry: &SourceRegistry,
    key: &SourceKey,
    id: Option<String>,
    page: Page,
) -> Result<Paged<FolderEntry>, SourceCallError> {
    let source = enabled_source(registry, key.as_str())?;
    let library = library_of(&*source, key.as_str())?;
    let id = bounded_folder_id(id).map_err(SourceCallError::Refused)?;
    library
        .folder(id.as_deref(), library_page(page))
        .await
        .map_err(|error| library_failed(key.as_str(), error))
}

/// One album with its tracks in album order. The ref names the source that
/// answers (V2-D25), so no source key is passed.
#[tauri::command]
pub async fn library_album(
    state: State<'_, AppState>,
    album: AlbumRef,
) -> Result<AlbumDetail, String> {
    album_of(&state.sources, &album)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn album_of(
    registry: &SourceRegistry,
    album: &AlbumRef,
) -> Result<AlbumDetail, SourceCallError> {
    let key = album.source();
    let source = enabled_source(registry, key)?;
    let library = library_of(&*source, key)?;
    library
        .album(album)
        .await
        .map_err(|error| library_failed(key, error))
}

/// One artist with its albums. The ref names the source that answers (V2-D25).
#[tauri::command]
pub async fn library_artist(
    state: State<'_, AppState>,
    artist: ArtistRef,
) -> Result<ArtistDetail, String> {
    artist_of(&state.sources, &artist)
        .await
        .map_err(|error| call_failed(&state, error))
}

async fn artist_of(
    registry: &SourceRegistry,
    artist: &ArtistRef,
) -> Result<ArtistDetail, SourceCallError> {
    let key = artist.source();
    let source = enabled_source(registry, key)?;
    let library = library_of(&*source, key)?;
    library
        .artist(artist)
        .await
        .map_err(|error| library_failed(key, error))
}

/// Load a persisted session from the store, refreshing on `401`.
///
/// Returns `Ok(None)` when there is no stored token or it can no longer be
/// used, so the UI can fall back to the login screen without a hard error.
/// `config\tidal_session.json`: the account's country and user id from the
/// last online sign-in or restore (no secrets; tokens stay in the keyring),
/// so the app can start offline and play cached tracks.
fn saved_session_path() -> Option<std::path::PathBuf> {
    crate::config::config_path().map(|path| path.with_file_name("tidal_session.json"))
}

fn load_saved_session(path: Option<&std::path::Path>) -> Option<SessionInfo> {
    let text = std::fs::read_to_string(path?).ok()?;
    serde_json::from_str(&text).ok()
}

fn save_session(path: Option<&std::path::Path>, session: &SessionInfo) {
    let Some(path) = path else { return };
    match serde_json::to_vec(session) {
        Ok(bytes) => {
            if let Err(e) = std::fs::write(path, bytes) {
                tracing::warn!("could not save the session info: {e}");
            }
        }
        Err(e) => tracing::warn!("could not encode the session info: {e}"),
    }
}

/// How a stored login was restored.
#[derive(Debug, PartialEq)]
enum Restored {
    Online(SessionInfo, TokenSet),
    /// TIDAL was unreachable: the saved session info with the stored
    /// tokens. The client refreshes them on its first 401 once online.
    Offline(SessionInfo, TokenSet),
}

async fn restore_tokens(
    http: &reqwest::Client,
    base_url: &str,
    token_url: &str,
    store: &dyn TokenStore,
    saved: Option<SessionInfo>,
) -> Result<Option<Restored>, String> {
    let tokens = match store.load() {
        Ok(Some(tokens)) => tokens,
        Ok(None) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    // Only a network failure falls back to the saved session; a rejected
    // login must still lead to the sign-in screen.
    let offline = |e: &Error, tokens: TokenSet| {
        if e.is_transient() || matches!(e, Error::Io(_)) {
            if matches!(e, Error::Tls(_)) {
                // Issue #10: name the likely culprit, not just the error.
                tracing::warn!(
                    "TIDAL unreachable at startup: the secure connection failed, so something \
                     on this network may be intercepting it (antivirus HTTPS scanning, a \
                     proxy or VPN, a captive portal) ({e}); starting offline"
                );
            } else {
                tracing::warn!("TIDAL unreachable at startup ({e}); starting offline");
            }
            saved
                .clone()
                .map(|session| Restored::Offline(session, tokens))
        } else {
            None
        }
    };
    match auth::fetch_session(http, base_url, &tokens.access_token).await {
        Ok(session) => Ok(Some(Restored::Online(session, tokens))),
        Err(Error::Unauthorized) => {
            let refresh_token = match tokens.refresh_token.clone() {
                Some(rt) => rt,
                None => return Ok(None),
            };
            let refreshed = match auth::refresh(
                http,
                token_url,
                &refresh_token,
                Some(refresh_token.as_str()),
            )
            .await
            {
                Ok(refreshed) => refreshed,
                Err(e) => return Ok(offline(&e, tokens)),
            };
            store.save(&refreshed).map_err(|e| e.to_string())?;
            match auth::fetch_session(http, base_url, &refreshed.access_token).await {
                Ok(session) => Ok(Some(Restored::Online(session, refreshed))),
                Err(e) => Ok(offline(&e, refreshed)),
            }
        }
        Err(e) => Ok(offline(&e, tokens)),
    }
}

/// The page's first call at startup. It returns once the engine exists, with or
/// without a TIDAL session: Local plays with TIDAL signed out (V2-D2), so the UI
/// may call playback after it whatever it gets back.
#[tauri::command]
pub async fn auth_restore(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<SessionInfoDto>, String> {
    let http = oxitide_tidal::http_client();
    let store = state
        .token_store()
        .ok_or_else(|| "token store unavailable".to_string())?;
    let saved_path = saved_session_path();
    let saved = load_saved_session(saved_path.as_deref());
    let restored = restore_tokens(&http, API_BASE, TOKEN_URL, store.as_ref(), saved).await?;
    state.wait_for_player().await?;
    let (session, tokens) = match restored {
        None => return Ok(None),
        Some(Restored::Online(session, tokens)) => {
            save_session(saved_path.as_deref(), &session);
            (session, tokens)
        }
        Some(Restored::Offline(session, tokens)) => (session, tokens),
    };
    let client = TidalClient::new(http, API_BASE, TOKEN_URL, session.clone(), tokens, store);
    state.set_client(client)?;
    state.clear_session_expired();
    mark_migrated(&app, &state).await;
    crate::remote::host::session_changed(&state, crate::remote::events::SessionKind::Ok);
    crate::perf::mark("auth_restored");
    Ok(Some(SessionInfoDto {
        country_code: session.country_code,
        user_id: session.user_id,
    }))
}

fn require_client(state: &State<'_, AppState>) -> Result<TidalClient, String> {
    state
        .client
        .read()
        .map_err(|_| "state poisoned".to_string())?
        .clone()
        .ok_or_else(|| "not logged in".to_string())
}

/// The player for a playback command. It is built at startup, so it is missing
/// only while that build runs, or after the build failed; signing in or out has
/// no say in it (V2-D2).
fn require_player(state: &AppState) -> Result<Arc<Player>, String> {
    state
        .player()
        .ok_or_else(|| "playback is not ready".to_string())
}

/// Build the app's playback engine: the router as its resolver, the output, the
/// media sessions, Discord and the event subscribers. It runs once at startup,
/// on its own thread (`main.rs`); nothing else builds an engine (V2-D2).
pub(crate) fn build_player(
    app: &tauri::AppHandle,
    sources: Arc<crate::sources::SourceRegistry>,
    config: &Config,
    cache: Arc<DiskCache>,
) -> Result<Player, String> {
    // One resolver for the engine: the router dispatches by the ref's source
    // (V2-D24). TIDAL's resolver lives in the registry, built at sign-in.
    let local = sources.local();
    let resolver = Arc::new(crate::sources::Router::new(sources));
    let engine = Engine::new(
        resolver,
        || Arc::new(HttpFetcher::default()),
        crate::player::real_output(),
        config.streaming.quality.to_quality(),
        cache,
        config.streaming.allow_fallback,
    );
    engine.set_output(
        if config.audio.output_device.is_empty() {
            None
        } else {
            Some(config.audio.output_device.clone())
        },
        config.audio.mode_for(&config.audio.output_device),
    );
    engine.set_exclusive_fallback(config.audio.exclusive_fallback);
    // Every app listener runs on `oxitide-events`, never on the thread that
    // emits (the playback worker, mostly): see `engine_events` (issue #20).
    let mut relay = crate::engine_events::Relay::default();
    // AutoMix's stored measures (V2 T43): the Local source's in-memory cache, which lives
    // as long as the process. Its window follows the engine's own events; the listener
    // only records them (`LocalSource::playback_event`). The relay hop only delays a
    // window the analysis thread loads in the background anyway; a track whose stored
    // measures are not in yet at a transition is measured live.
    if let Some(local) = local {
        engine.set_measure_source(Some(
            local.measure_cache() as Arc<dyn oxitide_audio::analysis::MeasureSource>
        ));
        let watched = Arc::downgrade(&local);
        relay.add(move |event| {
            if let Some(local) = watched.upgrade() {
                local.playback_event(&event);
            }
        });
    }
    engine.set_dsp(config.dsp.clone());
    engine
        .handle(EngineCmd::SetVolume(config.audio.volume))
        .map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    #[cfg(windows)]
    let smtc_sender = {
        let mut found = None;
        match app.get_webview_window("main").map(|window| window.hwnd()) {
            Some(Ok(hwnd)) => {
                match crate::media_controls::MediaSession::spawn(
                    engine.clone(),
                    hwnd.0 as isize,
                    config.integrations.smtc,
                ) {
                    Ok(session) => {
                        found = Some(session.sender());
                        state.set_media(session);
                    }
                    Err(e) => tracing::warn!("SMTC disabled: {e}"),
                }
            }
            Some(Err(e)) => tracing::warn!("SMTC disabled (no HWND): {e}"),
            None => tracing::warn!("SMTC disabled (no main window)"),
        }
        found
    };
    #[cfg(target_os = "linux")]
    let smtc_sender = {
        let mut found = None;
        match crate::media_controls::MediaSession::spawn(
            engine.clone(),
            config.integrations.smtc,
            app.clone(),
        ) {
            Ok(session) => {
                found = Some(session.sender());
                state.set_media(session);
            }
            Err(e) => tracing::warn!("MPRIS disabled: {e}"),
        }
        found
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    let smtc_sender: Option<crate::media_controls::SessionSender> = None;
    let discord_sender = match crate::discord::DiscordPresence::spawn(config.integrations.discord) {
        Ok(service) => {
            let sender = service.sender();
            state.set_discord(service);
            Some(sender)
        }
        Err(e) => {
            tracing::warn!("Discord presence disabled: {e}");
            None
        }
    };

    let handle = app.clone();
    let last_track = std::sync::Mutex::new(None);
    let queue_gate = crate::player::QueueGate::default();
    // The tray tooltip only names the track; skip the shell call for state
    // events that keep it (volume, seek, flags).
    let tooltip_track: std::sync::Mutex<Option<Option<TrackRef>>> = std::sync::Mutex::new(None);
    let set_tooltip = move |handle: &tauri::AppHandle,
                            item: Option<&oxitide_audio::queue::QueueItem>| {
        let id = item.map(|i| i.track_id.clone());
        let mut last = tooltip_track.lock().unwrap();
        if last.as_ref() != Some(&id) {
            *last = Some(id);
            crate::tray::update_tooltip(handle, item);
        }
    };
    relay.add(move |event| {
        let app_state = handle.state::<AppState>();
        if app_state.player().is_some() {
            if let Some(saver) = app_state.session_saver() {
                saver.record(&event);
            }
        }
        if let EngineEvent::Error { code, .. } = &event {
            if code == "auth" {
                handle.state::<AppState>().engine_auth_failed();
            } else if code.starts_with("cast_") {
                // "<device> didn't respond" (§5.7); the ends come from the cast itself.
                handle
                    .state::<AppState>()
                    .cast
                    .controller
                    .engine_error(code);
            }
        }
        match &event {
            EngineEvent::NowPlaying(item) => {
                set_tooltip(&handle, item.as_ref());
            }
            EngineEvent::State(snapshot) => {
                set_tooltip(&handle, snapshot.current.as_ref());
                let view = crate::thumbbar::View {
                    playing: snapshot.playing,
                    has_track: snapshot.current.is_some(),
                };
                crate::thumbbar::set_view(&handle, view);
            }
            _ => {}
        }
        if smtc_sender.is_some() || discord_sender.is_some() {
            let mut last = last_track.lock().unwrap();
            let (updates, next) = crate::media_controls::plan(&event, last.clone());
            *last = next;
            for update in updates {
                if let Some(sender) = &smtc_sender {
                    sender.send(update.clone());
                }
                if let Some(sender) = &discord_sender {
                    sender.send(update);
                }
            }
        }
        crate::position_feed::emit(&handle, queue_gate.dto(event));
    });
    let scrobble_handle = app.clone();
    relay.add(move |event| {
        if let Some(scrobbler) = scrobble_handle.state::<AppState>().scrobbler() {
            scrobbler.on_player_event(&event);
        }
    });
    let history_handle = app.clone();
    relay.add(move |event| {
        if let Some(history) = history_handle.state::<AppState>().history() {
            history.record(&event);
        }
    });
    // Autoplay: a no-op unless the last queued track is current.
    let autoplay_handle = app.clone();
    relay.add(move |event| {
        autoplay_handle
            .state::<AppState>()
            .autoplay
            .on_event(&event, &autoplay_handle);
    });
    // Phone remote (Track 11): a no-op unless the remote is on and a phone
    // is connected.
    let remote_handle = app.clone();
    relay.add(move |event| {
        if let Some(remote) = remote_handle.state::<AppState>().remote() {
            remote.on_engine_event(&event);
        }
    });
    // The output picker's learned capabilities (spec §7): a bit-perfect
    // exclusive playback on the selected device proves what it can play. A
    // notice means the open fell back (another device), so it proves nothing.
    let caps_handle = app.clone();
    let last_learned = std::sync::Mutex::new(None::<(String, u32, u16)>);
    relay.add(move |event| {
        let EngineEvent::State(snapshot) = &event else {
            return;
        };
        if !snapshot.bit_perfect
            || snapshot.output_mode != OutputMode::Exclusive
            || snapshot.bit_perfect_notice.is_some()
        {
            return;
        }
        let Some(stream) = snapshot.stream.as_ref() else {
            return;
        };
        let state = caps_handle.state::<AppState>();
        let id = state.config.lock().unwrap().audio.output_device.clone();
        let key = (id, stream.sample_rate, stream.bit_depth);
        let mut last = last_learned.lock().unwrap();
        if last.as_ref() != Some(&key) {
            state.device_caps.record_played(&key.0, key.1, key.2);
            *last = Some(key);
        }
    });
    // TIDAL formats (UP-D4): a TIDAL track that has played a few seconds proves
    // its real format at the tier it was served. The settle time keeps a stream
    // that is still the previous track's (a gapless or crossfade hand-over) from
    // being learned for the next one.
    let formats_handle = app.clone();
    let last_format = std::sync::Mutex::new(None::<String>);
    relay.add(move |event| {
        let EngineEvent::State(snapshot) = &event else {
            return;
        };
        if snapshot.position_ms < 3_000 {
            return;
        }
        let (Some(current), Some(stream)) = (snapshot.current.as_ref(), snapshot.stream.as_ref())
        else {
            return;
        };
        if current.track_id.source() != "tidal" {
            return;
        }
        let Some(tier) = stream.quality else {
            return;
        };
        let id = current.track_id.id().to_owned();
        let mut last = last_format.lock().unwrap();
        if last.as_deref() == Some(id.as_str()) {
            return;
        }
        formats_handle.state::<AppState>().tidal_formats.record(
            crate::tidal_formats::KnownFormat {
                id: id.clone(),
                tier,
                codec: stream.codec.clone(),
                bit_depth: stream.bit_depth,
                sample_rate: stream.sample_rate,
            },
        );
        *last = Some(id);
    });
    // A perf run also records when playback waits for bytes (S16's read-ahead health),
    // stamped with when the engine emitted, not when the relay reached it.
    if let Some(session) = crate::perf::session() {
        session.buffering_watched();
        relay.add_timed(move |event, emitted| session.engine_event(&event, emitted));
    }
    relay.start(&engine);
    engine.set_perf_hook(std::sync::Arc::new(crate::perf::audio_event));
    crate::perf::mark("player_built");
    Ok(Player { engine })
}

use oxitide_tidal::feed::FeedActivity;
use oxitide_tidal::folders::{CollectionEntry, CollectionFolder};
use oxitide_tidal::models::{
    Album, AlbumInfo, Artist, ArtistDiscography, ArtistProfile, Mix, Playlist, SearchResults,
    Track, TrackCredits,
};
use oxitide_tidal::pages::{MixDetail, PageItem, PageSection};
use oxitide_tidal::profiles::{EditableProfile, ProfileArt, ProfileEdit, UserProfile};

#[tauri::command]
pub async fn get_home(state: State<'_, AppState>) -> Result<Vec<PageSection>, String> {
    require_client(&state)?
        .home_page()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// Home's Rewind link and "Your listening history" row (TIDAL's v2 home feed).
#[tauri::command]
pub async fn get_home_extras(
    state: State<'_, AppState>,
) -> Result<oxitide_tidal::home::HomeExtras, String> {
    require_client(&state)?
        .home_extras()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// Every listening-history mix: the history row's View all.
#[tauri::command]
pub async fn get_history_mixes(state: State<'_, AppState>) -> Result<Vec<PageItem>, String> {
    require_client(&state)?
        .history_mixes()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_explore(state: State<'_, AppState>) -> Result<Vec<PageSection>, String> {
    require_client(&state)?
        .explore_page()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// A page a page link opens (Explore's genres, moods, decades). The path is
/// re-checked here: it comes back from the webview, not straight from TIDAL.
#[tauri::command]
pub async fn get_page(
    state: State<'_, AppState>,
    path: String,
) -> Result<Vec<PageSection>, String> {
    if !oxitide_tidal::pages::is_page_path(&path) {
        return Err("invalid page path".into());
    }
    require_client(&state)?
        .page(&path)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_feed(state: State<'_, AppState>) -> Result<Vec<FeedActivity>, String> {
    require_client(&state)?
        .feed_activities()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_lyrics(
    state: State<'_, AppState>,
    track_id: TrackRef,
    title: String,
    artist: String,
    album: Option<String>,
    duration_secs: u64,
) -> Result<Option<LyricsDto>, String> {
    let service = state
        .lyrics()
        .ok_or_else(|| "lyrics unavailable".to_string())?;
    let req = LyricsRequest {
        track_id,
        title,
        artist,
        album,
        duration_secs,
    };
    // A local track needs no TIDAL session: its own files first, then lrclib by name
    // (V2-D13). Nothing about the file is sent anywhere.
    if req.track_id.is_source("local") {
        if !state.sources.is_enabled("local") {
            return Ok(None);
        }
        let file = match state.sources.local() {
            Some(local) => crate::sources::local::lyrics_file(local, req.track_id.clone()).await,
            None => crate::lyrics::LocalLyricsFile::default(),
        };
        return Ok(service.get_local(&req, file).await);
    }
    let client = require_client(&state)?;
    Ok(service.get(&client, &req).await)
}

fn require_scrobbler(
    state: &State<'_, AppState>,
) -> Result<std::sync::Arc<crate::scrobble::ScrobblerService>, String> {
    state
        .scrobbler()
        .ok_or_else(|| "scrobbler unavailable".to_string())
}

#[tauri::command]
pub fn get_scrobble_status(
    state: State<'_, AppState>,
) -> Result<crate::scrobble::ScrobbleStatusDto, String> {
    Ok(require_scrobbler(&state)?.status())
}

#[tauri::command]
pub async fn lastfm_begin_auth(state: State<'_, AppState>) -> Result<String, String> {
    require_scrobbler(&state)?.lastfm_begin_auth().await
}

#[tauri::command]
pub async fn lastfm_complete_auth(
    state: State<'_, AppState>,
) -> Result<crate::scrobble::ScrobbleStatusDto, String> {
    require_scrobbler(&state)?.lastfm_complete_auth().await
}

#[tauri::command]
pub fn lastfm_cancel_auth(state: State<'_, AppState>) -> Result<(), String> {
    require_scrobbler(&state)?.lastfm_cancel_auth();
    Ok(())
}

#[tauri::command]
pub fn lastfm_disconnect(state: State<'_, AppState>) -> Result<(), String> {
    require_scrobbler(&state)?.lastfm_disconnect()?;
    Ok(())
}

#[tauri::command]
pub async fn listenbrainz_connect(
    state: State<'_, AppState>,
    token: String,
) -> Result<crate::scrobble::ScrobbleStatusDto, String> {
    require_scrobbler(&state)?.listenbrainz_connect(token).await
}

#[tauri::command]
pub fn listenbrainz_disconnect(state: State<'_, AppState>) -> Result<(), String> {
    require_scrobbler(&state)?.listenbrainz_disconnect()?;
    Ok(())
}

#[tauri::command]
pub fn set_scrobble_enabled(
    state: State<'_, AppState>,
    service: String,
    enabled: bool,
) -> Result<(), String> {
    let scrobbler = require_scrobbler(&state)?;
    if service != crate::scrobble::LASTFM_SERVICE
        && service != crate::scrobble::LISTENBRAINZ_SERVICE
    {
        return Err("unknown scrobble service".to_string());
    }
    scrobbler.set_enabled(&service, enabled);
    let mut config = state.config();
    if service == crate::scrobble::LASTFM_SERVICE {
        config.scrobbling.lastfm_enabled = enabled;
    } else {
        config.scrobbling.listenbrainz_enabled = enabled;
    }
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub async fn get_favorite_mixes(state: State<'_, AppState>) -> Result<Vec<Mix>, String> {
    require_client(&state)?
        .all_favorite_mixes()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_mix(state: State<'_, AppState>, id: String) -> Result<MixDetail, String> {
    require_client(&state)?
        .mix_page(&id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_for_you(state: State<'_, AppState>) -> Result<Vec<PageSection>, String> {
    require_client(&state)?
        .for_you_page()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_track_radio(
    state: State<'_, AppState>,
    track_id: u64,
) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .track_radio(track_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist_radio(
    state: State<'_, AppState>,
    artist_id: u64,
) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .artist_radio(artist_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_similar_artists(
    state: State<'_, AppState>,
    artist_id: u64,
) -> Result<Vec<Artist>, String> {
    require_client(&state)?
        .similar_artists(artist_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_collection_items(
    state: State<'_, AppState>,
    folder_id: Option<String>,
    order: Option<String>,
) -> Result<Vec<CollectionEntry>, String> {
    let folder = folder_id.unwrap_or_else(|| "root".to_string());
    require_client(&state)?
        .collection_items(&folder, order.as_deref())
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn create_folder(
    state: State<'_, AppState>,
    name: String,
    parent_id: Option<String>,
) -> Result<CollectionFolder, String> {
    let parent = parent_id.unwrap_or_else(|| "root".to_string());
    require_client(&state)?
        .create_folder(&name, &parent)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn rename_folder(
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<(), String> {
    require_client(&state)?
        .rename_folder(&id, &name)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn remove_collection_entry(
    state: State<'_, AppState>,
    kind: String,
    id: String,
) -> Result<(), String> {
    require_client(&state)?
        .remove_collection_entry(&kind, &id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn move_playlists_to_folder(
    state: State<'_, AppState>,
    ids: Vec<String>,
    folder_id: String,
) -> Result<(), String> {
    require_client(&state)?
        .move_playlists(&ids, &folder_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_purchases(state: State<'_, AppState>) -> Result<Vec<PageItem>, String> {
    match require_client(&state)?.purchases(100, 0).await {
        Ok((items, _total)) => Ok(items),
        Err(Error::NotFound(_)) => Ok(Vec::new()),
        Err(e) => Err(state.fail_tidal(e)),
    }
}

#[tauri::command]
pub async fn get_album(state: State<'_, AppState>, id: u64) -> Result<Album, String> {
    require_client(&state)?
        .album(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_album_tracks(state: State<'_, AppState>, id: u64) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .album_tracks_all(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_album_info(state: State<'_, AppState>, id: u64) -> Result<AlbumInfo, String> {
    require_client(&state)?
        .album_info(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_track(state: State<'_, AppState>, id: u64) -> Result<Track, String> {
    require_client(&state)?
        .track(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_track_credits(
    state: State<'_, AppState>,
    id: u64,
) -> Result<TrackCredits, String> {
    require_client(&state)?
        .track_credits(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_playlist(state: State<'_, AppState>, id: String) -> Result<Playlist, String> {
    require_client(&state)?
        .playlist(&id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_playlist_tracks(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .playlist_tracks_all(&id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist(state: State<'_, AppState>, id: u64) -> Result<Artist, String> {
    require_client(&state)?
        .artist(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// Only web URLs with a host can be handed to the system browser.
pub(crate) fn external_url(raw: &str) -> Result<reqwest::Url, String> {
    let parsed = reqwest::Url::parse(raw).map_err(|_| "invalid URL".to_string())?;
    match parsed.scheme() {
        "http" | "https" if parsed.host_str().is_some() => Ok(parsed),
        _ => Err("only http(s) URLs with a host can be opened".to_string()),
    }
}

#[tauri::command]
pub fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let parsed = external_url(&url)?;
    app.opener()
        .open_url(parsed.as_str(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_artist_profile(
    state: State<'_, AppState>,
    id: u64,
) -> Result<ArtistProfile, String> {
    require_client(&state)?
        .artist_profile(id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist_top_tracks(
    state: State<'_, AppState>,
    artist_id: u64,
    limit: u32,
) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .artist_top_tracks(artist_id, limit)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist_albums(
    state: State<'_, AppState>,
    artist_id: u64,
    filter: ArtistDiscography,
    limit: u32,
    offset: u32,
) -> Result<Vec<Album>, String> {
    require_client(&state)?
        .artist_albums(artist_id, filter, limit, offset)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist_top_tracks_page(
    state: State<'_, AppState>,
    artist_id: u64,
    limit: u32,
    offset: u32,
) -> Result<TrackPageDto, String> {
    let (items, total) = require_client(&state)?
        .artist_top_tracks_page(artist_id, limit, offset)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    Ok(TrackPageDto {
        items,
        total,
        offset,
        limit,
    })
}

#[tauri::command]
pub async fn get_artist_albums_all(
    state: State<'_, AppState>,
    artist_id: u64,
    filter: ArtistDiscography,
) -> Result<Vec<Album>, String> {
    require_client(&state)?
        .artist_albums_all(artist_id, filter)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_artist_page(
    state: State<'_, AppState>,
    artist_id: u64,
) -> Result<Vec<PageSection>, String> {
    require_client(&state)?
        .artist_page(artist_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn search(state: State<'_, AppState>, query: String) -> Result<SearchResults, String> {
    require_client(&state)?
        .search(&query, &["tracks", "albums", "artists", "playlists"], 20, 0)
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// One page of a single result type (Explore's filter chips): `kind` is
/// `tracks`, `albums`, `artists` or `playlists`; the other groups come back
/// empty.
#[tauri::command]
pub async fn search_type(
    state: State<'_, AppState>,
    query: String,
    kind: String,
    offset: u32,
) -> Result<SearchResults, String> {
    const KINDS: [&str; 4] = ["tracks", "albums", "artists", "playlists"];
    let Some(kind) = KINDS.iter().find(|k| **k == kind) else {
        return Err(format!("unknown search type: {kind}"));
    };
    let mut results = require_client(&state)?
        .search(&query, &[kind], 50, offset)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    results.top_hit = None;
    Ok(results)
}

#[tauri::command]
pub async fn get_favorite_tracks(state: State<'_, AppState>) -> Result<Vec<Track>, String> {
    require_client(&state)?
        .all_favorite_tracks()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_favorite_albums(state: State<'_, AppState>) -> Result<Vec<Album>, String> {
    require_client(&state)?
        .all_favorite_albums()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_favorite_artists(state: State<'_, AppState>) -> Result<Vec<Artist>, String> {
    require_client(&state)?
        .all_favorite_artists()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// The signed-in account's TIDAL profile; `None` when TIDAL has none.
#[tauri::command]
pub async fn get_my_profile(state: State<'_, AppState>) -> Result<Option<UserProfile>, String> {
    require_client(&state)?
        .my_profile()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// A user's public playlists (the "Public playlists" shelf of a profile).
#[tauri::command]
pub async fn get_user_public_playlists(
    state: State<'_, AppState>,
    user_id: u64,
) -> Result<Vec<Playlist>, String> {
    require_client(&state)?
        .user_public_playlists(user_id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// A rejected profile edit reads as TIDAL worded it ("handle already
/// taken"); anything else as usual.
fn profile_error(state: &State<'_, AppState>, error: Error) -> String {
    match oxitide_tidal::profiles::api_error_detail(&error) {
        Some(detail) => detail,
        None => state.fail_tidal(error),
    }
}

/// The signed-in account's own artist: every profile edit targets it, never
/// an id the page passes.
async fn own_artist_id(state: &State<'_, AppState>, client: &TidalClient) -> Result<u64, String> {
    client
        .my_profile()
        .await
        .map_err(|e| state.fail_tidal(e))?
        .and_then(|profile| profile.artist_id)
        .ok_or_else(|| "TIDAL has no editable profile for this account".to_string())
}

#[tauri::command]
pub async fn get_editable_profile(state: State<'_, AppState>) -> Result<EditableProfile, String> {
    let client = require_client(&state)?;
    let artist_id = own_artist_id(&state, &client).await?;
    client
        .editable_profile(artist_id)
        .await
        .map_err(|e| profile_error(&state, e))
}

/// Save the profile editor: the name/handle/link change is validated with a
/// dry run first (nothing is written if TIDAL rejects it), then written; the
/// bio is written last. Answers the profile as TIDAL now has it.
#[tauri::command]
pub async fn update_my_profile(
    state: State<'_, AppState>,
    edit: ProfileEdit,
    bio: Option<String>,
) -> Result<EditableProfile, String> {
    let client = require_client(&state)?;
    let artist_id = own_artist_id(&state, &client).await?;
    client
        .update_profile(artist_id, &edit, true)
        .await
        .map_err(|e| profile_error(&state, e))?;
    client
        .update_profile(artist_id, &edit, false)
        .await
        .map_err(|e| profile_error(&state, e))?;
    if let Some(text) = bio {
        let current = client
            .editable_profile(artist_id)
            .await
            .map_err(|e| profile_error(&state, e))?;
        let bio_id = current.bio_id.ok_or_else(|| {
            "This profile has no bio to edit yet; add one on TIDAL first".to_string()
        })?;
        client
            .update_profile_bio(&bio_id, &text)
            .await
            .map_err(|e| profile_error(&state, e))?;
    }
    client
        .editable_profile(artist_id)
        .await
        .map_err(|e| profile_error(&state, e))
}

/// Upload a new profile picture, banner or logo: `image_base64` is the
/// chosen file (JPEG or PNG), shaped for `art` here (`profile_art.rs`), then
/// uploaded. Answers the URL of the file the app shows when TIDAL lists one
/// (a picture is shown from it until TIDAL's artist record catches up).
#[tauri::command]
pub async fn upload_my_profile_art(
    state: State<'_, AppState>,
    art: ProfileArt,
    image_base64: String,
) -> Result<Option<String>, String> {
    use base64::Engine as _;
    let client = require_client(&state)?;
    let artist_id = own_artist_id(&state, &client).await?;
    if image_base64.len() > crate::profile_art::MAX_INPUT_BYTES / 3 * 4 + 4 {
        return Err("That picture is too large (20 MB at most).".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(image_base64.trim())
        .map_err(|_| "could not read the picture".to_string())?;
    let prepared =
        tauri::async_runtime::spawn_blocking(move || crate::profile_art::prepare(&bytes, art))
            .await
            .map_err(|e| e.to_string())??;
    client
        .upload_profile_art(
            artist_id,
            art,
            prepared.bytes,
            prepared.content_type,
            &prepared.md5_hex,
            &prepared.md5_base64,
        )
        .await
        .map_err(|e| profile_error(&state, e))
}

/// Clear the profile's picture, banner or logo.
#[tauri::command]
pub async fn remove_my_profile_art(
    state: State<'_, AppState>,
    art: ProfileArt,
) -> Result<(), String> {
    let client = require_client(&state)?;
    let artist_id = own_artist_id(&state, &client).await?;
    client
        .remove_profile_art(artist_id, art)
        .await
        .map_err(|e| profile_error(&state, e))
}

#[tauri::command]
pub async fn set_favorite_track(
    state: State<'_, AppState>,
    track_id: u64,
    favorite: bool,
) -> Result<(), String> {
    require_client(&state)?
        .set_favorite_track(track_id, favorite)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    favorite_written(&state, FavoriteChange::track(track_id, favorite));
    Ok(())
}

#[tauri::command]
pub async fn set_favorite_album(
    state: State<'_, AppState>,
    album_id: u64,
    favorite: bool,
) -> Result<(), String> {
    require_client(&state)?
        .set_favorite_album(album_id, favorite)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    favorite_written(&state, FavoriteChange::album(album_id, favorite));
    Ok(())
}

#[tauri::command]
pub async fn set_favorite_artist(
    state: State<'_, AppState>,
    artist_id: u64,
    favorite: bool,
) -> Result<(), String> {
    require_client(&state)?
        .set_favorite_artist(artist_id, favorite)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    favorite_written(&state, FavoriteChange::artist(artist_id, favorite));
    Ok(())
}

#[tauri::command]
pub async fn get_favorite_ids(state: State<'_, AppState>) -> Result<FavoriteIds, String> {
    require_client(&state)?
        .favorite_ids()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// Every Save for Later id, by kind (videos only counted).
#[tauri::command]
pub async fn get_save_for_later_ids(state: State<'_, AppState>) -> Result<LaterIds, String> {
    require_client(&state)?
        .later_ids()
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// One Save for Later page, newest first, hydrated into the usual models.
#[derive(Serialize)]
pub struct LaterPageDto {
    pub items: Vec<LaterEntry>,
    pub cursor: Option<String>,
    /// Videos on this page, which OxiTide does not show.
    pub videos: u32,
}

#[tauri::command]
pub async fn get_save_for_later_page(
    state: State<'_, AppState>,
    cursor: Option<String>,
) -> Result<LaterPageDto, String> {
    let client = require_client(&state)?;
    let page = client
        .later_page(cursor.as_deref())
        .await
        .map_err(|e| state.fail_tidal(e))?;
    let videos = page
        .items
        .iter()
        .filter(|item| item.kind == LaterKind::Video)
        .count() as u32;
    let items = client
        .later_entries(page.items)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    Ok(LaterPageDto {
        items,
        cursor: page.cursor,
        videos,
    })
}

/// Save to or remove from Save for Later. TIDAL skipping an item that is
/// already saved counts as success (spec SL-D7).
#[tauri::command]
pub async fn set_save_for_later(
    state: State<'_, AppState>,
    kind: LaterKind,
    id: String,
    saved: bool,
) -> Result<(), String> {
    let client = require_client(&state)?;
    let items = [(kind, id)];
    let result = if saved {
        client.later_add(&items).await.map(|_| ())
    } else {
        client.later_remove(&items).await
    };
    result.map_err(|e| match e {
        Error::Api {
            status: 409,
            message,
        } if message.contains("TOO_MANY_ITEMS") => "Save for Later is full".to_string(),
        e => state.fail_tidal(e),
    })
}

/// The playlist's collaborator invitation, reused for the session until it
/// nears expiry (spec CO-D3). `renew` deletes the current link first, so it
/// stops working.
#[tauri::command]
pub async fn playlist_invite(
    state: State<'_, AppState>,
    uuid: String,
    renew: bool,
) -> Result<PlaylistInvite, String> {
    let client = require_client(&state)?;
    if renew {
        if let Some(old) = state.invites.take(&uuid) {
            client
                .delete_share(&old.share_id)
                .await
                .map_err(|e| state.fail_tidal(e))?;
        }
    } else if let Some(invite) = state.invites.get(&uuid) {
        return Ok(invite);
    }
    let invite = client
        .create_playlist_invite(&uuid)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    state.invites.insert(&uuid, invite.clone());
    Ok(invite)
}

/// The owner, then the collaborators.
#[tauri::command]
pub async fn playlist_members(
    state: State<'_, AppState>,
    uuid: String,
) -> Result<Vec<PlaylistMember>, String> {
    require_client(&state)?
        .playlist_members(&uuid)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn create_playlist(
    state: State<'_, AppState>,
    name: String,
    description: String,
) -> Result<Playlist, String> {
    require_client(&state)?
        .create_playlist(&name, &description)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn set_playlist_public(
    state: State<'_, AppState>,
    id: String,
    is_public: bool,
) -> Result<(), String> {
    require_client(&state)?
        .set_playlist_public(&id, is_public)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn rename_playlist(
    state: State<'_, AppState>,
    id: String,
    title: String,
    description: String,
) -> Result<(), String> {
    require_client(&state)?
        .rename_playlist(&id, &title, &description)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn delete_playlist(state: State<'_, AppState>, id: String) -> Result<(), String> {
    require_client(&state)?
        .delete_playlist(&id)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn add_playlist_tracks(
    state: State<'_, AppState>,
    id: String,
    track_ids: Vec<u64>,
    allow_duplicates: bool,
) -> Result<Vec<u64>, String> {
    require_client(&state)?
        .add_playlist_tracks(&id, &track_ids, allow_duplicates)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn remove_playlist_items(
    state: State<'_, AppState>,
    id: String,
    indices: Vec<u32>,
) -> Result<(), String> {
    require_client(&state)?
        .remove_playlist_items(&id, &indices)
        .await
        .map_err(|e| state.fail_tidal(e))
}

/// One removed playlist row, as it was before the removal (undo).
#[derive(Debug, Clone, Deserialize)]
pub struct RemovedPlaylistRow {
    pub index: u32,
    pub track_id: u64,
}

/// Undo of `remove_playlist_items`: put the rows back at their indices.
#[tauri::command]
pub async fn restore_playlist_items(
    state: State<'_, AppState>,
    id: String,
    rows: Vec<RemovedPlaylistRow>,
) -> Result<(), String> {
    let rows: Vec<(u32, u64)> = rows.iter().map(|row| (row.index, row.track_id)).collect();
    require_client(&state)?
        .restore_playlist_items(&id, &rows)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn move_playlist_items(
    state: State<'_, AppState>,
    id: String,
    indices: Vec<u32>,
    to_index: u32,
) -> Result<(), String> {
    require_client(&state)?
        .move_playlist_items(&id, &indices, to_index)
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_user_playlists(state: State<'_, AppState>) -> Result<Vec<Playlist>, String> {
    require_client(&state)?
        .all_user_playlists()
        .await
        .map_err(|e| state.fail_tidal(e))
}

#[tauri::command]
pub async fn get_favorite_tracks_page(
    state: State<'_, AppState>,
    offset: u32,
    limit: u32,
) -> Result<TrackPageDto, String> {
    let (items, total) = require_client(&state)?
        .favorite_tracks_page(limit, offset)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    Ok(TrackPageDto {
        items,
        total,
        offset,
        limit,
    })
}

#[tauri::command]
pub async fn get_playlist_tracks_page(
    state: State<'_, AppState>,
    id: String,
    offset: u32,
    limit: u32,
) -> Result<TrackPageDto, String> {
    let (items, total) = require_client(&state)?
        .playlist_tracks_page(&id, limit, offset)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    Ok(TrackPageDto {
        items,
        total,
        offset,
        limit,
    })
}

/// One page-feed track as the UI sends it for instant playback: embedded
/// metadata is used when complete, otherwise the id is resolved server-side.
#[derive(Debug, Clone, Deserialize)]
pub struct PageTrackDto {
    pub id: u64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub artists: Option<Vec<String>>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub duration: Option<u32>,
    #[serde(default)]
    pub cover: Option<String>,
    #[serde(default)]
    pub explicit: Option<bool>,
}

impl PageTrackDto {
    /// The queue item when the payload carried enough metadata; `None` asks
    /// the caller to resolve the track by id.
    fn embedded(&self) -> Option<QueueItem> {
        let title = self.title.as_deref().filter(|title| !title.is_empty())?;
        let artists = self
            .artists
            .as_ref()
            .filter(|artists| !artists.is_empty())?;
        let duration = self.duration.filter(|duration| *duration > 0)?;
        Some(QueueItem {
            track_id: TrackRef::tidal(self.id),
            title: title.to_string(),
            artist: artists.join(", "),
            album: self.album.clone().unwrap_or_default(),
            duration_secs: duration,
            cover: self.cover.as_deref().and_then(ArtRef::from_legacy_str),
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        })
    }
}

/// Build queue items for `ids`, preserving input order, with at most four
/// TIDAL requests in flight. Fails on the first fetch error. `flags` receives
/// every observed `explicit` value so session saves and later filters can use it.
async fn queue_items_from_ids(
    client: &TidalClient,
    ids: &[u64],
    flags: Option<&crate::track_flags::TrackFlagsStore>,
) -> Result<Vec<QueueItem>, Error> {
    let mut results: Vec<Option<QueueItem>> = vec![None; ids.len()];
    let mut pending = ids.iter().copied().enumerate();
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..4 {
        let Some((index, id)) = pending.next() else {
            break;
        };
        let client = client.clone();
        set.spawn(async move { (index, client.track(id).await) });
    }
    while let Some(joined) = set.join_next().await {
        let (index, result) = joined.map_err(|e| Error::Task(e.to_string()))?;
        let track = result?;
        if let Some(store) = flags {
            store.record_explicit(TrackRef::tidal(track.id), track.explicit);
        }
        results[index] = Some(queue_item_from_track(&track));
        if let Some((next_index, next_id)) = pending.next() {
            let client = client.clone();
            set.spawn(async move { (next_index, client.track(next_id).await) });
        }
    }
    Ok(results.into_iter().flatten().collect())
}

/// Queue metadata for a track, matching the UI's `trackToQueueItem`.
pub(crate) fn queue_item_from_track(track: &Track) -> QueueItem {
    QueueItem {
        track_id: TrackRef::tidal(track.id),
        title: track.title.clone(),
        artist: track
            .artists
            .iter()
            .map(|a| a.name.clone())
            .collect::<Vec<_>>()
            .join(", "),
        album: track
            .album
            .as_ref()
            .map(|a| a.title.clone())
            .unwrap_or_default(),
        duration_secs: track.duration,
        cover: track
            .album
            .as_ref()
            .and_then(|a| a.cover.as_deref())
            .and_then(ArtRef::from_legacy_str),
        artist_refs: track
            .artists
            .iter()
            .map(|a| ArtistLink {
                artist: ArtistRef::tidal(a.id),
                name: a.name.clone(),
            })
            .collect(),
        album_id: track.album.as_ref().map(|a| AlbumRef::tidal(a.id)),
        autoplay: false,
        ordinal: None,
    }
}

/// Queue items for page-feed tracks, preserving order. Complete embedded
/// metadata skips the per-track API call (spec §5.4); incomplete entries fall
/// back to `queue_items_from_ids`, so a partial payload still plays.
async fn queue_items_from_page_items(
    client: &TidalClient,
    items: &[PageTrackDto],
    flags: Option<&crate::track_flags::TrackFlagsStore>,
) -> Result<Vec<QueueItem>, Error> {
    let mut seen = std::collections::HashSet::new();
    let missing: Vec<u64> = items
        .iter()
        .filter(|item| item.embedded().is_none())
        .map(|item| item.id)
        .filter(|id| seen.insert(*id))
        .collect();
    let resolved: std::collections::HashMap<u64, QueueItem> = if missing.is_empty() {
        std::collections::HashMap::new()
    } else {
        queue_items_from_ids(client, &missing, flags)
            .await?
            .into_iter()
            .filter_map(|item| item.track_id.tidal_id().map(|id| (id, item)))
            .collect()
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(entry) = item.embedded() {
            if let (Some(store), Some(explicit)) = (flags, item.explicit) {
                store.record_explicit(TrackRef::tidal(item.id), explicit);
            }
            out.push(entry);
        } else if let Some(entry) = resolved.get(&item.id).cloned() {
            out.push(entry);
        } else {
            return Err(Error::NotFound(format!("tracks/{}", item.id)));
        }
    }
    Ok(out)
}

/// Fetch the requested tracks and filter them; kept for the id-only path.
async fn resolve_playable_items(
    client: &TidalClient,
    ids: &[u64],
    flags: Option<&crate::track_flags::TrackFlagsStore>,
    content: &crate::config::ContentConfig,
) -> Result<(Vec<QueueItem>, Vec<u64>), Error> {
    let items = queue_items_from_ids(client, ids, flags).await?;
    filter_playable_items(client, ids, items, flags, content).await
}

/// Apply the active content filters to already-resolved queue items. Unknown
/// flags never block; AI enrichment uses `ids` to batch-fetch TIDAL flags.
pub(crate) async fn filter_playable_items(
    client: &TidalClient,
    ids: &[u64],
    items: Vec<QueueItem>,
    flags: Option<&crate::track_flags::TrackFlagsStore>,
    content: &crate::config::ContentConfig,
) -> Result<(Vec<QueueItem>, Vec<u64>), Error> {
    if !content.block_explicit && !content.block_ai {
        let kept_ids = items
            .iter()
            .filter_map(|item| item.track_id.tidal_id())
            .collect();
        return Ok((items, kept_ids));
    }
    let refs: Vec<TrackRef> = ids.iter().map(|id| TrackRef::tidal(*id)).collect();
    let known: std::collections::HashMap<TrackRef, crate::track_flags::TrackFlagEntry> = match flags
    {
        Some(store) => {
            if content.block_ai {
                store.enrich(client, &refs).await?;
            }
            store.known(&refs).into_iter().collect()
        }
        None => std::collections::HashMap::new(),
    };
    let mut kept_items = Vec::new();
    let mut kept_ids = Vec::new();
    for item in items {
        // TIDAL's flags only; another source's ref is not blocked by them.
        let entry = known.get(&item.track_id);
        let blocked = crate::track_flags::is_blocked(
            entry.and_then(|entry| entry.explicit),
            entry.and_then(|entry| entry.ai),
            content,
        );
        if !blocked {
            if let Some(id) = item.track_id.tidal_id() {
                kept_ids.push(id);
            }
            kept_items.push(item);
        }
    }
    Ok((kept_items, kept_ids))
}

/// Play a list of track ids (resolved server-side), replacing the queue.
/// Content filters are enforced here as a backstop for every UI path.
#[tauri::command]
pub async fn play_track_ids(
    state: State<'_, AppState>,
    ids: Vec<u64>,
    start: usize,
    shuffle: Option<bool>,
) -> Result<(), String> {
    if ids.is_empty() {
        return Err("no tracks".to_string());
    }
    let client = require_client(&state)?;
    let content = state.config().content;
    let store = state.track_flags();
    let (items, kept_ids) = resolve_playable_items(&client, &ids, store.as_deref(), &content)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    if items.is_empty() {
        return Err("all tracks are hidden by your content filters".to_string());
    }
    let start = crate::track_flags::remap_start(&ids, &kept_ids, start);
    let player = require_player(&state)?;
    let cmd = if shuffle.unwrap_or(false) {
        EngineCmd::PlayShuffled { items }
    } else {
        EngineCmd::PlayContext { items, start }
    };
    crate::perf::note_play_command();
    player.engine.handle(cmd).map_err(|e| e.to_string())
}

/// Play page-feed tracks, using embedded metadata and resolving only the
/// items whose payload was incomplete. Content filters are enforced here as
/// the backstop for every UI path.
#[tauri::command]
pub async fn play_page_items(
    state: State<'_, AppState>,
    items: Vec<PageTrackDto>,
    start: usize,
    shuffle: Option<bool>,
) -> Result<(), String> {
    if items.is_empty() {
        return Err("no tracks".to_string());
    }
    let client = require_client(&state)?;
    let content = state.config().content;
    let store = state.track_flags();
    let ids: Vec<u64> = items.iter().map(|item| item.id).collect();
    let queue = queue_items_from_page_items(&client, &items, store.as_deref())
        .await
        .map_err(|e| state.fail_tidal(e))?;
    let (queue, kept_ids) = filter_playable_items(&client, &ids, queue, store.as_deref(), &content)
        .await
        .map_err(|e| state.fail_tidal(e))?;
    if queue.is_empty() {
        return Err("all tracks are hidden by your content filters".to_string());
    }
    let start = crate::track_flags::remap_start(&ids, &kept_ids, start);
    let player = require_player(&state)?;
    let cmd = if shuffle.unwrap_or(false) {
        EngineCmd::PlayShuffled { items: queue }
    } else {
        EngineCmd::PlayContext {
            items: queue,
            start,
        }
    };
    crate::perf::note_play_command();
    player.engine.handle(cmd).map_err(|e| e.to_string())
}

/// Start playing `items` at `start`. `shuffle` starts a fully shuffled
/// context; otherwise a new context honours the shuffle flag (the picked track
/// first, the rest shuffled). `keep_order` is a queue jump: the items are the
/// queue itself and keep their order.
///
/// Returns the context the play started, for `queue_extend_context`.
#[tauri::command]
pub fn play_tracks(
    state: State<'_, AppState>,
    items: Vec<QueueItem>,
    start: usize,
    shuffle: Option<bool>,
    keep_order: Option<bool>,
) -> Result<u64, String> {
    let (items, start) = unblocked_items(&state, items, start)?;
    let player = require_player(&state)?;
    let cmd = if shuffle.unwrap_or(false) {
        EngineCmd::PlayShuffled { items }
    } else if keep_order.unwrap_or(false) {
        EngineCmd::PlayTracks { items, start }
    } else {
        EngineCmd::PlayContext { items, start }
    };
    crate::perf::note_play_command();
    player.engine.play(cmd).map_err(|e| e.to_string())
}

/// Add the rest of a context a play started from the rows it had loaded (a
/// search play's artist tracks, a Tracks play's favorites), only while
/// `context`, the one `play_tracks` returned, is still queued; with shuffle on
/// they are shuffled in. Returns whether they joined the queue.
#[tauri::command]
pub fn queue_extend_context(
    state: State<'_, AppState>,
    items: Vec<QueueItem>,
    context: u64,
) -> Result<bool, String> {
    let (items, _) = unblocked_items(&state, items, 0)?;
    let player = require_player(&state)?;
    Ok(player.engine.extend_context(items, context))
}

#[tauri::command]
pub fn play_pause(state: State<'_, AppState>) -> Result<(), String> {
    let player = require_player(&state)?;
    crate::perf::note_play_command();
    player
        .engine
        .handle(EngineCmd::PlayPause)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn next(state: State<'_, AppState>) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Next)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn prev(state: State<'_, AppState>) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Prev)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn seek(state: State<'_, AppState>, position_ms: u64) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Seek(position_ms))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_volume(state: State<'_, AppState>, volume: f32, persist: bool) -> Result<(), String> {
    let player = require_player(&state)?;
    // Fixed (exclusive on a device with its own volume control): the engine
    // ignores the command, and the saved slider must stay what shared mode
    // will apply again.
    if player.engine.state().volume_fixed {
        return Ok(());
    }
    player
        .engine
        .handle(EngineCmd::SetVolume(volume))
        .map_err(|e| e.to_string())?;
    if persist && saves_volume(&player.engine.state()) {
        let mut config = state.config();
        config.audio.volume = volume.clamp(0.0, 1.0);
        config.save()?;
        state.set_config(config);
    }
    Ok(())
}

/// Whether a volume the user set is the PC's to keep: not while it is held at 100% (ASIO,
/// fixed exclusive output), and not while casting, when it is the device's (spec §5.4; the
/// PC's own volume comes back on the handback).
pub(crate) fn saves_volume(state: &oxitide_audio::engine::PlaybackState) -> bool {
    !state.volume_fixed && state.cast.is_none()
}

#[tauri::command]
pub fn fade_and_pause(state: State<'_, AppState>, duration_ms: u64) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::FadeAndPause { duration_ms })
        .map_err(|e| e.to_string())
}

/// One page of the local history log, newest first.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryPageDto {
    pub items: Vec<crate::history::HistoryRecord>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
}

#[tauri::command(async)]
pub fn get_history_page(
    state: State<'_, AppState>,
    offset: usize,
    limit: usize,
) -> Result<HistoryPageDto, String> {
    let limit = limit.clamp(1, 500);
    let (items, total) = match state.history() {
        Some(store) => store.page(offset, limit),
        None => (Vec::new(), 0),
    };
    Ok(HistoryPageDto {
        items,
        total,
        offset,
        limit,
    })
}

#[tauri::command(async)]
pub fn get_stats(
    state: State<'_, AppState>,
    offset_minutes: i32,
) -> Result<crate::history::Stats, String> {
    Ok(match state.history() {
        Some(store) => store.stats(offset_minutes),
        None => crate::history::Stats::default(),
    })
}

/// An artist's most played tracks from the play history, most plays first (the
/// Artists page's panel); empty with the history off.
#[tauri::command(async)]
pub fn get_artist_top_plays(
    state: State<'_, AppState>,
    artist: ArtistRef,
    limit: usize,
) -> Result<Vec<crate::history::TopTrack>, String> {
    let limit = limit.clamp(1, 50);
    Ok(match state.history() {
        Some(store) => store.artist_top_tracks(&artist, limit),
        None => Vec::new(),
    })
}

#[tauri::command(async)]
pub fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(store) = state.history() {
        store.clear();
    }
    Ok(())
}

#[tauri::command]
pub fn set_history_enabled(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    if let Some(store) = state.history() {
        store.set_enabled(enabled);
    }
    let mut config = state.config();
    config.history.enabled = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_history_max_entries(
    state: State<'_, AppState>,
    max_entries: usize,
) -> Result<(), String> {
    let max_entries = max_entries.clamp(1, 1_000_000);
    if let Some(store) = state.history() {
        store.set_max_entries(max_entries);
    }
    let mut config = state.config();
    config.history.max_entries = max_entries;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Local play counts for track sorting; every requested ref is answered (0
/// when unplayed or when history is unavailable).
#[tauri::command(async)]
pub fn get_play_counts(
    state: State<'_, AppState>,
    ids: Vec<TrackRef>,
) -> Result<Vec<PlayCountDto>, String> {
    let counts = state
        .history()
        .map(|store| store.play_counts(&ids))
        .unwrap_or_default();
    Ok(ids
        .into_iter()
        .map(|track_id| {
            let plays = counts.get(&track_id).copied().unwrap_or(0);
            PlayCountDto { track_id, plays }
        })
        .collect())
}

/// Album release dates for track sorting, cached on disk; unknown ids are
/// omitted (fail open). Offline or signed out, only cached dates answer.
#[tauri::command]
pub async fn get_album_release_dates(
    state: State<'_, AppState>,
    ids: Vec<u64>,
) -> Result<Vec<AlbumDateDto>, String> {
    let store = state.album_dates();
    let dates = match require_client(&state) {
        Ok(client) => store
            .enrich(&client, &ids)
            .await
            .map_err(|e| state.fail_tidal(e))?,
        Err(_) => store.known(&ids),
    };
    Ok(dates
        .into_iter()
        .map(|(album_id, release_date)| AlbumDateDto {
            album_id,
            release_date,
        })
        .collect())
}

#[tauri::command]
pub async fn get_track_flags(
    state: State<'_, AppState>,
    ids: Vec<u64>,
) -> Result<Vec<TrackFlagDto>, String> {
    let Some(store) = state.track_flags() else {
        return Ok(Vec::new());
    };
    let refs: Vec<TrackRef> = ids.iter().map(|id| TrackRef::tidal(*id)).collect();
    let entries = match require_client(&state) {
        Ok(client) => store
            .enrich(&client, &refs)
            .await
            .map_err(|e| state.fail_tidal(e))?,
        // Not logged in: cached flags only; unknown stays unknown.
        Err(_) => store.known(&refs),
    };
    Ok(entries
        .into_iter()
        .filter_map(|(track_id, entry)| {
            Some(TrackFlagDto {
                track_id: track_id.tidal_id()?,
                explicit: entry.explicit,
                ai: entry.ai,
            })
        })
        .collect())
}

#[tauri::command]
pub fn set_block_explicit(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.content.block_explicit = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Autoplay on or off. Off drops the upcoming suggestions (the current track
/// keeps playing); on fills at once when the last track is already current.
#[tauri::command]
pub fn set_autoplay(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut config = state.config();
    config.playback.autoplay = enabled;
    config.save()?;
    state.set_config(config);
    state.autoplay.set_enabled(enabled);
    if let Some(player) = state.player() {
        if enabled {
            state.autoplay.consider(&player.engine.state(), &app);
        } else {
            state.autoplay.prune(&player.engine);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_block_ai(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.content.block_ai = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_show_labels(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.content.show_labels = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_shuffle(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::SetShuffle(enabled))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_repeat(state: State<'_, AppState>, mode: RepeatMode) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::SetRepeat(mode))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn queue_reorder(state: State<'_, AppState>, from: usize, to: usize) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Reorder { from, to })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn queue_remove(state: State<'_, AppState>, index: usize) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Remove(index))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn queue_clear(state: State<'_, AppState>) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Clear)
        .map_err(|e| e.to_string())
}

/// Enforce a just-changed content filter on the live queue: the explicit
/// toggle clears it (official parity), the AI toggle removes only blocked
/// items and advances playback when the current track is removed. No-op when
/// the scope's filter is off or nothing is blocked.
#[tauri::command]
pub async fn apply_content_filters(
    state: State<'_, AppState>,
    scope: String,
) -> Result<(), String> {
    let content = state.config().content;
    match crate::track_flags::filter_action(&scope, &content) {
        crate::track_flags::FilterAction::Noop => return Ok(()),
        crate::track_flags::FilterAction::Clear => {
            let Some(player) = state.player() else {
                return Ok(());
            };
            return player
                .engine
                .handle(EngineCmd::Clear)
                .map_err(|e| e.to_string());
        }
        crate::track_flags::FilterAction::Prune => {}
    }
    let Some(player) = state.player() else {
        return Ok(());
    };
    let snapshot = player.engine.state();
    if snapshot.queue.is_empty() {
        return Ok(());
    }
    let refs: Vec<TrackRef> = snapshot
        .queue
        .iter()
        .map(|item| item.track_id.clone())
        .collect();
    let entries = match state.track_flags() {
        Some(store) => match require_client(&state) {
            Ok(client) => store
                .enrich(&client, &refs)
                .await
                .map_err(|e| state.fail_tidal(e))?,
            Err(_) => store.known(&refs),
        },
        None => Vec::new(),
    };
    let known: std::collections::HashMap<TrackRef, crate::track_flags::TrackFlagEntry> =
        entries.into_iter().collect();
    let blocked: Vec<bool> = snapshot
        .queue
        .iter()
        .map(|item| {
            let entry = known.get(&item.track_id);
            crate::track_flags::is_blocked(
                entry.and_then(|entry| entry.explicit),
                entry.and_then(|entry| entry.ai),
                &content,
            )
        })
        .collect();
    let outcome =
        crate::track_flags::plan_prune(snapshot.queue.len(), snapshot.current_index, &blocked);
    if outcome.remove.is_empty() {
        return Ok(());
    }
    if outcome.current_removed {
        let keep: Vec<QueueItem> = snapshot
            .queue
            .iter()
            .zip(blocked.iter())
            .filter(|(_, blocked)| !**blocked)
            .map(|(item, _)| item.clone())
            .collect();
        if keep.is_empty() {
            return player
                .engine
                .handle(EngineCmd::Clear)
                .map_err(|e| e.to_string());
        }
        let start = outcome.new_current.unwrap_or(0);
        let cmd = if snapshot.playing {
            EngineCmd::PlayTracks { items: keep, start }
        } else {
            EngineCmd::RestoreSession {
                items: keep,
                start,
                position_ms: 0,
                shuffle: snapshot.shuffle,
                repeat: snapshot.repeat,
            }
        };
        player.engine.handle(cmd).map_err(|e| e.to_string())?;
    } else {
        for index in outcome.remove {
            player
                .engine
                .handle(EngineCmd::Remove(index))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn retry(state: State<'_, AppState>) -> Result<(), String> {
    let player = require_player(&state)?;
    player.engine.retry().map_err(|e| e.to_string())
}

/// The queue items the active filters allow, with `start` moved to match. A
/// local track is judged from the flag its row noted (V2-D13: the explicit tag
/// in the file); nothing is fetched, and the list that came is the list that
/// goes when no filter applies. Everything hidden is an error, as for TIDAL.
pub(crate) fn unblocked_items(
    state: &AppState,
    items: Vec<QueueItem>,
    start: usize,
) -> Result<(Vec<QueueItem>, usize), String> {
    if items.is_empty() {
        return Ok((items, start));
    }
    let content = state.config().content;
    let store = state.track_flags();
    let (kept, start) = crate::track_flags::drop_blocked_local(
        items,
        start,
        |item| &item.track_id,
        store.as_deref(),
        &content,
    );
    if kept.is_empty() {
        return Err("all tracks are hidden by your content filters".to_string());
    }
    Ok((kept, start))
}

/// "Add to queue": after the tracks added earlier that are still to play, else
/// right after the current track (`Queue::push`). Use `queue_insert` with the
/// queue length to append at the very end.
#[tauri::command]
pub fn queue_add(state: State<'_, AppState>, items: Vec<QueueItem>) -> Result<(), String> {
    let (items, _) = unblocked_items(&state, items, 0)?;
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::Enqueue { items })
        .map_err(|e| e.to_string())
}

/// "Play next": insert right after the current track.
#[tauri::command]
pub fn queue_play_next(state: State<'_, AppState>, items: Vec<QueueItem>) -> Result<(), String> {
    let (items, _) = unblocked_items(&state, items, 0)?;
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::EnqueueNext { items })
        .map_err(|e| e.to_string())
}

/// Insert at queue slot `index` (a drag dropped on the queue rail).
#[tauri::command]
pub fn queue_insert(
    state: State<'_, AppState>,
    index: usize,
    items: Vec<QueueItem>,
) -> Result<(), String> {
    let (items, _) = unblocked_items(&state, items, 0)?;
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::EnqueueAt { index, items })
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn get_playback_state(state: State<'_, AppState>) -> Result<crate::player::StateDto, String> {
    let player = require_player(&state)?;
    Ok(crate::player::StateDto::full(player.engine.state()))
}

/// One track's cached flags as the UI enrichment store expects them.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrackFlagDto {
    pub track_id: u64,
    pub explicit: Option<bool>,
    pub ai: Option<bool>,
}

/// Local play count for one track (track sorting, multi-sort spec §4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayCountDto {
    pub track_id: TrackRef,
    pub plays: u32,
}

/// An album's release date (`YYYY-MM-DD`), `None` when TIDAL has none.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AlbumDateDto {
    pub album_id: u64,
    pub release_date: Option<String>,
}

/// The persisted session as the UI should apply it, or `None` when no usable
/// file exists. Playback is applied paused by `restore_session`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RestoredSessionDto {
    pub queue: Vec<QueueItem>,
    pub current_index: usize,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub play_source: Option<PlaylistRef>,
    /// What started the queue (the player bar's "From …" line).
    pub play_from: Option<crate::session::PlayFrom>,
    /// Last known stream for the restored current track (detailed quality
    /// display before playback opens a stream).
    pub stream: Option<oxitide_audio::engine::StreamMeta>,
}

#[tauri::command(async)]
pub fn get_restored_session(
    state: State<'_, AppState>,
) -> Result<Option<RestoredSessionDto>, String> {
    let Some(path) = crate::session::session_path() else {
        return Ok(None);
    };
    let Some(session) = crate::session::load(&path) else {
        return Ok(None);
    };
    let content = state.config().content;
    let filtered = crate::session::filter_session_queue(
        session.queue,
        session.current_index,
        session.position_ms,
        &content,
    );
    Ok(Some(RestoredSessionDto {
        current_index: filtered.current_index.unwrap_or(0),
        position_ms: filtered.position_ms,
        shuffle: session.shuffle,
        repeat: session.repeat,
        play_source: session.play_source,
        play_from: session.play_from,
        stream: session.stream,
        queue: filtered.items.into_iter().map(QueueItem::from).collect(),
    }))
}

#[tauri::command]
pub fn restore_session(
    state: State<'_, AppState>,
    items: Vec<QueueItem>,
    start: usize,
    position_ms: u64,
    shuffle: bool,
    repeat: RepeatMode,
) -> Result<(), String> {
    let player = require_player(&state)?;
    player
        .engine
        .handle(EngineCmd::RestoreSession {
            items,
            start,
            position_ms,
            shuffle,
            repeat,
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_play_source(
    state: State<'_, AppState>,
    id: Option<PlaylistRef>,
    from: Option<crate::session::PlayFrom>,
) -> Result<(), String> {
    if let Some(saver) = state.session_saver() {
        saver.set_play_source(id, from);
    }
    Ok(())
}

#[tauri::command]
pub fn clear_session(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(saver) = state.session_saver() {
        saver.clear();
    }
    Ok(())
}

#[tauri::command]
pub fn perf_mark(name: String) {
    crate::perf::mark(&name);
}

/// Perf runs end through the normal exit path (session flush, history
/// finalize) instead of a forced kill. A no-op outside a perf session.
#[tauri::command]
pub fn perf_quit(app: tauri::AppHandle) -> Result<(), String> {
    if crate::perf::session().is_none() {
        return Err("no perf session".into());
    }
    app.exit(0);
    Ok(())
}

/// Perf scenario S12: closes the main window as the title bar's close button
/// does, so the real close-to-tray path runs (window state saved, window
/// hidden, WebView2 idled). Only in a perf session.
#[tauri::command]
pub fn perf_close_window(app: tauri::AppHandle) -> Result<(), String> {
    if crate::perf::session().is_none() {
        return Err("no perf session".into());
    }
    let window = app.get_webview_window("main").ok_or("no main window")?;
    window.close().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_perf_snapshot() -> crate::perf::PerfSnapshot {
    crate::perf::snapshot()
}

#[tauri::command]
pub fn perf_submit_ui_metrics(metrics: serde_json::Value) {
    crate::perf::ui_metrics(metrics);
}

/// Perf-session-only: builds a 10k-track play context so the S7 gate can
/// measure queue construction without touching playback. Errors outside a
/// session, so normal runs cannot reach it.
#[tauri::command]
pub fn perf_queue_build(items: Vec<QueueItem>, start: usize) -> Result<(), String> {
    perf_queue_build_items(items, start)
}

/// Perf scenario S18: what the fake device and cloud queue have seen, against the
/// engine's queue (`crate::perf_cast`). `None` in every other run and in a build
/// without `perf-cast`, which is how the driver tells such an exe apart. Async: a read
/// with no ordering to keep.
#[tauri::command(async)]
pub fn perf_cast_status(state: State<'_, AppState>) -> Option<crate::perf_cast::PerfCastStatus> {
    let fake = crate::perf_cast::active()?;
    if !state.cast.is_perf_fake() {
        return None;
    }
    let engine = state.player().map(|player| player.engine.clone());
    Some(fake.status(engine.as_ref()))
}

fn perf_queue_build_items(items: Vec<QueueItem>, start: usize) -> Result<(), String> {
    if crate::perf::session().is_none() {
        return Err("no perf session".into());
    }
    let mut queue = oxitide_audio::queue::Queue::default();
    queue.play_context(items, start);
    Ok(())
}

/// The output picker's list (spec `2026-11-05-oxitide-output-device-picker-design.md`):
/// connected devices with their saved settings and known capabilities, plus
/// selected or pinned devices that are unplugged. Starts capability checks for
/// devices not checked yet; `output_devices_changed` fires when they finish.
#[tauri::command(async)]
pub fn get_output_devices(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> OutputDeviceListDto {
    let devices = crate::player::enumerate_devices();
    *state.last_devices.lock().unwrap() = devices.clone();
    let config = state.config();
    // The device playing exclusively right now would look busy to a check.
    let busy = state
        .player()
        .filter(|player| player.engine.audio_status().mode == OutputMode::Exclusive)
        .map(|_| match config.audio.output_device.as_str() {
            "" => devices
                .iter()
                .find(|d| d.is_default && d.group != DeviceGroup::Asio)
                .map(|d| d.id.clone())
                .unwrap_or_default(),
            id => id.to_string(),
        });
    start_capability_checks(&app, &state, &devices, busy.as_deref());
    let mut list = device_list_dto(devices, &config.audio, |id| state.device_caps.caps_for(id));
    list.icons = config.ui.device_icons;
    list
}

/// Check the unchecked devices one at a time on a worker thread (a WASAPI
/// format sweep is 20–80 ms; an ASIO driver load can take longer), then tell
/// the UI to read the list again.
fn start_capability_checks(
    app: &tauri::AppHandle,
    state: &AppState,
    devices: &[OutputDevice],
    skip: Option<&str>,
) {
    if !state.device_caps.begin_probing() {
        return;
    }
    let pending = state.device_caps.take_unchecked(devices, skip);
    if pending.is_empty() {
        state.device_caps.end_probing();
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("oxitide-device-caps".into())
        .spawn(move || {
            let state = app.state::<AppState>();
            let mut found = false;
            for device in pending {
                if let Some(caps) = oxitide_audio::devices::probe_caps(&device) {
                    state.device_caps.store_probed(&device.id, caps);
                    found = true;
                }
            }
            state.device_caps.end_probing();
            if found {
                let _ = app.emit("output_devices_changed", ());
            }
        });
    if spawned.is_err() {
        state.device_caps.end_probing();
    }
}

/// Keep the name a selected or pinned device was last seen with, so its row
/// still reads right while it is unplugged.
fn remember_device(state: &AppState, config: &mut Config, id: &str) {
    if id.is_empty() {
        return;
    }
    let last = state.last_devices.lock().unwrap();
    if let Some(device) = last.iter().find(|device| device.id == id) {
        let prefs = config.audio.devices.entry(id.to_string()).or_default();
        prefs.name = device.name.clone();
        prefs.system_name = device.system_name.clone();
        prefs.transport = crate::player::transport_name(device.transport).to_string();
    }
}

/// Select the output device; it opens in its own Shared/Exclusive mode
/// (spec DP-D13: one reopen at the position). While casting, any pick (the
/// current device too) moves playback back to the PC (T66): the cast stops as
/// *Stop* does, the output applies, and the PC plays on only if the device was
/// playing. Both pickers (the quality menu, Settings → Output) call this.
#[tauri::command]
pub fn set_output_device(state: State<'_, AppState>, device_id: String) -> Result<(), String> {
    let player = require_player(&state)?;
    let mut config = state.config();
    let device = if device_id.is_empty() {
        None
    } else {
        Some(device_id.clone())
    };
    let mode = config.audio.mode_for(&device_id);
    state
        .cast
        .controller
        .to_pc(&player.engine, || player.engine.set_output(device, mode));
    config.audio.output_device = device_id.clone();
    remember_device(&state, &mut config, &device_id);
    config.audio.prune_devices();
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// One device's Shared/Exclusive mode. Reopens only when it is the selected
/// device. ASIO drivers are always exclusive.
#[tauri::command]
pub fn set_device_mode(
    state: State<'_, AppState>,
    device_id: String,
    mode: OutputMode,
) -> Result<(), String> {
    if oxitide_audio::output::is_asio_device(&device_id) {
        return Err("ASIO drivers are always exclusive".into());
    }
    let mut config = state.config();
    config
        .audio
        .devices
        .entry(device_id.clone())
        .or_default()
        .mode = mode;
    if config.audio.output_device == device_id {
        if let Some(player) = state.player() {
            player.engine.set_output_mode(mode);
        }
    }
    remember_device(&state, &mut config, &device_id);
    config.audio.prune_devices();
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The picker's per-device choices; each field is optional.
#[derive(Debug, Default, Deserialize)]
pub struct DevicePrefsPatch {
    pub nickname: Option<String>,
    pub icon: Option<String>,
    pub pinned: Option<bool>,
    pub hidden: Option<bool>,
}

/// Longest nickname kept (in characters).
const NICKNAME_MAX: usize = 64;

/// Apply a picker patch to `audio`. Pure, so its rules are tested here.
fn apply_device_prefs(
    audio: &mut crate::config::AudioConfig,
    device_id: &str,
    patch: DevicePrefsPatch,
) -> Result<(), String> {
    if device_id.is_empty() {
        return Err("System default has no device settings".into());
    }
    if patch.hidden == Some(true) && audio.output_device == device_id {
        return Err("Switch to another device before hiding this one".into());
    }
    if let Some(icon) = &patch.icon {
        let icon = if icon == "auto" { "" } else { icon.as_str() };
        if !crate::config::DEVICE_ICONS.contains(&icon) {
            return Err(format!("unknown device icon: {icon}"));
        }
    }
    let prefs = audio.devices.entry(device_id.to_string()).or_default();
    if let Some(nickname) = patch.nickname {
        prefs.nickname = nickname.trim().chars().take(NICKNAME_MAX).collect();
    }
    if let Some(icon) = patch.icon {
        prefs.icon = if icon == "auto" { String::new() } else { icon };
    }
    if let Some(hidden) = patch.hidden {
        prefs.hidden = hidden;
    }
    match patch.pinned {
        Some(true) if !audio.pinned.iter().any(|id| id == device_id) => {
            audio.pinned.push(device_id.to_string())
        }
        Some(false) => audio.pinned.retain(|id| id != device_id),
        _ => {}
    }
    Ok(())
}

/// Nickname, icon, pin or hide one device (spec DP-D6–DP-D9).
#[tauri::command]
pub fn set_device_prefs(
    state: State<'_, AppState>,
    device_id: String,
    patch: DevicePrefsPatch,
) -> Result<(), String> {
    let mut config = state.config();
    apply_device_prefs(&mut config.audio, &device_id, patch)?;
    remember_device(&state, &mut config, &device_id);
    config.audio.prune_devices();
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Icons on the picker rows and the quality menu (`ui.device_icons`).
#[tauri::command]
pub fn set_device_icons(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.device_icons = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Move a device's settings to the id it came back under (a USB DAC on
/// another port, offered by `get_output_devices` as `moved`). The selection
/// follows when it was on the old id.
#[tauri::command]
pub fn move_device_prefs(
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<(), String> {
    if from.is_empty() || to.is_empty() || from == to {
        return Ok(());
    }
    let mut config = state.config();
    if config.audio.devices.contains_key(&to) {
        return Ok(());
    }
    let Some(prefs) = config.audio.devices.remove(&from) else {
        return Ok(());
    };
    config.audio.devices.insert(to.clone(), prefs);
    for pin in config.audio.pinned.iter_mut() {
        if *pin == from {
            *pin = to.clone();
        }
    }
    if config.audio.output_device == from {
        config.audio.output_device = to.clone();
        if let Some(player) = state.player() {
            player
                .engine
                .set_output(Some(to.clone()), config.audio.mode_for(&to));
        }
    }
    remember_device(&state, &mut config, &to);
    config.audio.prune_devices();
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_preferred_quality(
    state: State<'_, AppState>,
    quality: QualityDto,
) -> Result<(), String> {
    let player = require_player(&state)?;
    // While casting the engine restarts nothing (it is the device's stream); the device
    // gets the new quality with `updateServerInfo`, from its next track.
    player.engine.set_quality(quality.to_quality());
    state.cast.controller.set_quality(quality.to_quality());
    let mut config = state.config();
    config.streaming.quality = quality;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// "Don't show again" on the exclusive-mode volume warning.
#[tauri::command]
pub fn set_exclusive_volume_warning(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    let mut config = state.config();
    config.audio.exclusive_volume_warning = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_exclusive_fallback(
    state: State<'_, AppState>,
    mode: ExclusiveFallback,
) -> Result<(), String> {
    let player = require_player(&state)?;
    player.engine.set_exclusive_fallback(mode);
    let mut config = state.config();
    config.audio.exclusive_fallback = mode;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Replace the sound-processing settings (EQ, ReplayGain, crossfade). Applies
/// live to the playing track and persists the sanitized values.
#[tauri::command]
pub fn set_dsp_settings(
    state: State<'_, AppState>,
    settings: DspSettings,
) -> Result<DspSettings, String> {
    let settings = settings.sanitized();
    if let Some(player) = state.player() {
        player.engine.set_dsp(settings.clone());
    }
    let mut config = state.config();
    config.dsp = settings.clone();
    config.save()?;
    state.set_config(config);
    Ok(settings)
}

/// AutoMix replay lab: the last transition re-planned and mixed in `style`
/// with the current crossfade settings, rendered in memory (never written to
/// disk). The payload is `[u32 LE header length][JSON header][16-bit WAV]`;
/// the header holds the report and where the overlap sits in the audio.
#[tauri::command(async)]
pub fn automix_render(
    state: State<'_, AppState>,
    style: TransitionStyle,
) -> Result<tauri::ipc::Response, String> {
    let player = require_player(&state)?;
    let mut settings = state.config().dsp.crossfade;
    settings.style = style;
    let rendered = player
        .engine
        .render_last_transition(&settings)
        .ok_or("Nothing to replay yet: let a track end on its own with AutoMix on.")?;
    let header = serde_json::json!({
        "report": rendered.report,
        "overlap_start_ms": rendered.overlap_start_ms,
        "overlap_end_ms": rendered.overlap_end_ms,
    })
    .to_string();
    let wav = wav_pcm16(&rendered.samples, rendered.channels, rendered.rate);
    let mut payload = Vec::with_capacity(4 + header.len() + wav.len());
    payload.extend_from_slice(&(header.len() as u32).to_le_bytes());
    payload.extend_from_slice(header.as_bytes());
    payload.extend_from_slice(&wav);
    Ok(tauri::ipc::Response::new(payload))
}

/// A canonical 16-bit PCM WAV of interleaved normalized samples.
fn wav_pcm16(samples: &[f32], channels: usize, rate: u32) -> Vec<u8> {
    let channels = channels.max(1) as u16;
    let data_len = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_len as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&rate.to_le_bytes());
    wav.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    wav.extend_from_slice(&(channels * 2).to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32).round() as i16;
        wav.extend_from_slice(&v.to_le_bytes());
    }
    wav
}

#[tauri::command]
pub fn get_config(state: State<'_, AppState>) -> Result<Config, String> {
    // The renderer must never receive the Last.fm API secret; the UI uses
    // neither the key nor the secret. `Config::save` keeps the real value.
    let mut config = state.config();
    config.scrobbling.lastfm_api_secret = String::new();
    Ok(config)
}

#[tauri::command]
pub fn get_audio_status(state: State<'_, AppState>) -> Result<AudioStatusDto, String> {
    let player = require_player(&state)?;
    let status = player.engine.audio_status();
    Ok(AudioStatusDto {
        output_mode: status.mode,
        bit_perfect: status.bit_perfect,
        notice: status.notice,
    })
}

#[tauri::command]
pub fn get_cache_status(state: State<'_, AppState>) -> Result<CacheStatusDto, String> {
    let cache = require_cache(&state)?;
    let configured_dir = state.config().cache.dir.trim().to_string();
    Ok(CacheStatusDto {
        dir: cache.dir().display().to_string(),
        used_bytes: cache.size_bytes(),
        pending_bytes: cache.pending_bytes(),
        max_bytes: cache.max_bytes(),
        usable: cache.usable(),
        restart_pending: configured_dir != state.cache_dir_at_start(),
        configured_dir,
    })
}

/// The cache folder as typed or pasted: trimmed, without the quotes that
/// Windows' "Copy as path" adds.
fn clean_cache_dir(dir: &str) -> &str {
    let dir = dir.trim();
    dir.strip_prefix('"')
        .and_then(|d| d.strip_suffix('"'))
        .map_or(dir, str::trim)
}

/// Why a cache folder cannot be used, as a code the UI words: `relative`
/// (not an absolute path) or `unusable` (cannot create it or write there).
fn check_cache_dir(dir: &str) -> Result<(), String> {
    if dir.is_empty() {
        return Ok(());
    }
    let path = std::path::Path::new(dir);
    if !path.is_absolute() {
        return Err("relative".into());
    }
    if !oxitide_audio::cache::dir_is_usable(path) {
        return Err("unusable".into());
    }
    Ok(())
}

/// Settings → Storage → Cache location (issue #24): saves `cache.dir`, which
/// takes effect at the next start (the open cache serves the engine until
/// then). An empty `dir` restores the default folder. Before this, the only
/// way was editing config.toml, where a Windows path in double quotes broke
/// the file and reset every setting.
#[tauri::command]
pub fn set_cache_dir(state: State<'_, AppState>, dir: String) -> Result<(), String> {
    let dir = clean_cache_dir(&dir);
    check_cache_dir(dir)?;
    let mut config = state.config();
    config.cache.dir = dir.to_string();
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Settings → Cache → Location → Browse: the system folder picker, opened at
/// the configured cache folder (else the one in use). Returns the chosen
/// folder, or `None` when the picker is cancelled; it saves nothing, so the
/// UI passes the folder to `set_cache_dir`, which checks it. Only Rust opens
/// the dialog: the capability grants the webview no `dialog:` permission.
#[tauri::command]
pub async fn pick_cache_dir(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let state = app.state::<AppState>();
    let configured = state.config().cache.dir.trim().to_string();
    let start = if configured.is_empty() {
        state.cache().map(|cache| cache.dir().display().to_string())
    } else {
        Some(configured)
    };
    let mut dialog = app.dialog().file().set_parent(&window);
    if let Some(start) = start.filter(|dir| std::path::Path::new(dir).is_dir()) {
        dialog = dialog.set_directory(start);
    }
    // The blocking call waits on a channel the dialog answers, so it runs on
    // a blocking thread rather than holding an async runtime worker.
    let picked = tauri::async_runtime::spawn_blocking(move || dialog.blocking_pick_folder())
        .await
        .map_err(|e| e.to_string())?;
    picked
        .map(|path| {
            path.into_path()
                .map(|path| path.display().to_string())
                .map_err(|e| e.to_string())
        })
        .transpose()
}

/// Why `config.toml` could not be read at startup, if it could not (the app
/// then runs on defaults and the UI says so once per start).
#[tauri::command]
pub fn get_config_problem(state: State<'_, AppState>) -> Option<crate::config::ConfigProblem> {
    state.config_problem()
}

/// Opens the folder that holds `config.toml` and its backups.
#[tauri::command]
pub fn open_config_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = crate::config::config_path()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
        .ok_or_else(|| "no config directory available".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn clear_cache(state: State<'_, AppState>) -> Result<(), String> {
    require_cache(&state)?.clear();
    Ok(())
}

#[tauri::command]
pub fn set_allow_fallback(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let player = require_player(&state)?;
    player.engine.set_allow_fallback(enabled);
    let mut config = state.config();
    config.streaming.allow_fallback = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_quality_display(state: State<'_, AppState>, mode: QualityDisplay) -> Result<(), String> {
    let mut config = state.config();
    config.ui.quality_display = mode;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The real formats of the TIDAL tracks played here (UP-D4), oldest first. The
/// file is read on the blocking pool the first time.
#[tauri::command(async)]
pub async fn tidal_known_formats(
    app: tauri::AppHandle,
) -> Result<Vec<crate::tidal_formats::KnownFormat>, String> {
    tauri::async_runtime::spawn_blocking(move || app.state::<AppState>().tidal_formats.all())
        .await
        .map_err(|error| error.to_string())
}

/// One in-app shortcut's keys (UP-D2), replacing what it had; `keys: None`
/// returns it to the UI's default. `replace` names another action whose keys
/// change in the same write (the Settings reassign flow takes a key from it).
#[tauri::command]
pub fn set_shortcut(
    state: State<'_, AppState>,
    action: String,
    keys: Option<Vec<String>>,
    replace: Option<(String, Vec<String>)>,
) -> Result<(), String> {
    let check = |action: &str, keys: &[String]| {
        if crate::config::valid_shortcut(action, keys) {
            Ok(())
        } else {
            Err(format!("invalid shortcut for {action:?}"))
        }
    };
    check(&action, keys.as_deref().unwrap_or_default())?;
    if let Some((other, other_keys)) = &replace {
        check(other, other_keys)?;
    }
    let mut config = state.config();
    match keys {
        Some(keys) => config.shortcuts.insert(action, keys),
        None => config.shortcuts.remove(&action),
    };
    if let Some((other, other_keys)) = replace {
        config.shortcuts.insert(other, other_keys);
    }
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Every in-app shortcut back to the UI's defaults (UP-D2).
#[tauri::command]
pub fn reset_shortcuts(state: State<'_, AppState>) -> Result<(), String> {
    let mut config = state.config();
    if config.shortcuts.is_empty() {
        return Ok(());
    }
    config.shortcuts.clear();
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The search scope picked last (UP-D1): `"all"` or a source key.
#[tauri::command]
pub fn set_search_scope(state: State<'_, AppState>, scope: String) -> Result<(), String> {
    if !crate::config::valid_search_scope(&scope) {
        return Err(format!("invalid search scope: {scope:?}"));
    }
    let mut config = state.config();
    if config.ui.search_scope == scope {
        return Ok(());
    }
    config.ui.search_scope = scope;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_ui_mode(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
    mode: UiMode,
) -> Result<ModeLook, String> {
    let mut config = state.config();
    let look = config.ui.switch_mode(mode);
    config.save()?;
    crate::material::apply(&window, &config);
    state.set_config(config);
    Ok(look)
}

#[tauri::command]
pub fn set_theme(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
    theme: Theme,
) -> Result<(), String> {
    let mut config = state.config();
    config.ui.theme = theme;
    config.save()?;
    crate::material::apply(&window, &config);
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_instrument_tone(state: State<'_, AppState>, tone: InstrumentTone) -> Result<(), String> {
    let mut config = state.config();
    config.ui.instrument_tone = tone;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_typeface(state: State<'_, AppState>, typeface: Typeface) -> Result<(), String> {
    let mut config = state.config();
    config.ui.typeface = typeface;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_custom_typeface(state: State<'_, AppState>, name: String) -> Result<(), String> {
    let mut config = state.config();
    config.ui.custom_typeface = name;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_density(state: State<'_, AppState>, density: Density) -> Result<(), String> {
    let mut config = state.config();
    config.ui.density = density;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_cover_shape(state: State<'_, AppState>, shape: CoverShape) -> Result<(), String> {
    let mut config = state.config();
    config.ui.cover_shape = shape;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_sidebar_record_size(
    state: State<'_, AppState>,
    size: SidebarRecordSize,
) -> Result<(), String> {
    let mut config = state.config();
    config.ui.sidebar_record_size = size;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_sidebar_record_fade(
    state: State<'_, AppState>,
    fade: SidebarRecordFade,
) -> Result<(), String> {
    let mut config = state.config();
    config.ui.sidebar_record_fade = fade;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_grain(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.grain = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The floating panels' glass as stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PanelGlassDto {
    pub dim: u32,
    pub blur: u32,
}

/// Stores the floating panels' dim (10–90 %) and the glass's blur radius
/// (10–60 px), clamped, and returns what was stored.
#[tauri::command]
pub fn set_panel_glass(
    state: State<'_, AppState>,
    dim: u32,
    blur: u32,
) -> Result<PanelGlassDto, String> {
    let mut config = state.config();
    config.ui.panel_dim = clamp_panel_dim(dim);
    config.ui.panel_blur = clamp_panel_blur(blur);
    let stored = PanelGlassDto {
        dim: config.ui.panel_dim,
        blur: config.ui.panel_blur,
    };
    config.save()?;
    state.set_config(config);
    Ok(stored)
}

/// Where the accent comes from, in the current mode's look.
#[tauri::command]
pub fn set_accent(state: State<'_, AppState>, source: AccentSource) -> Result<(), String> {
    let mut config = state.config();
    config.ui.set_accent(source);
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The custom accent. Returns the code as stored; one that is not a colour changes nothing.
#[tauri::command]
pub fn set_accent_custom(state: State<'_, AppState>, color: String) -> Result<String, String> {
    let color = crate::palette::parse_color(&color)
        .map(crate::palette::color_code)
        .ok_or("not a color code")?;
    let mut config = state.config();
    config.ui.accent_custom = color.clone();
    config.save()?;
    state.set_config(config);
    Ok(color)
}

/// The accent roles of a chosen colour in one look (custom and system accents). `ground` is the
/// surface it lies on where the look's own is not known here (the Desktop tone).
#[tauri::command(async)]
pub fn accent_palette(
    color: String,
    theme: crate::palette::Room,
    mode: UiMode,
    tone: InstrumentTone,
    ground: Option<String>,
) -> Result<PaletteDto, String> {
    use crate::palette::{luminance, parse_color, seed_ceiling, seed_palette};
    let seed = parse_color(&color).ok_or("not a color code")?;
    let ceiling = match ground.as_deref().and_then(parse_color) {
        Some(ground) => luminance(ground),
        None => seed_ceiling(mode, tone, theme),
    };
    let palette = seed_palette(seed, theme, ceiling);
    Ok(PaletteDto::from(palette))
}

/// The desktop's accent as `#rrggbb`, or null when it reports none. The first call starts
/// following it; changes come as `system_accent` events.
#[tauri::command]
pub async fn get_system_accent(app: tauri::AppHandle) -> Option<String> {
    crate::system_accent::get(&app).await
}

/// The desktop's colours for Studio's Desktop tone, or null where there is no such thing
/// (Windows). The first call starts following them; changes come as `desktop_colors` events.
#[tauri::command]
pub async fn get_desktop_colors(
    app: tauri::AppHandle,
) -> Option<crate::desktop_tone::DesktopColors> {
    #[cfg(target_os = "linux")]
    return Some(crate::linux::colors::desktop_colors(&app).await);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = app;
        None
    }
}

/// Where the desktop's colours come from (Linux).
#[tauri::command]
pub fn set_color_source(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source: crate::desktop_tone::ColorSource,
) -> Result<(), String> {
    let mut config = state.config();
    config.linux.color_source = source;
    config.save()?;
    state.set_config(config);
    #[cfg(target_os = "linux")]
    crate::linux::colors::set_source(&app, source);
    #[cfg(not(target_os = "linux"))]
    let _ = app;
    Ok(())
}

#[tauri::command]
pub fn set_dynamic_color(state: State<'_, AppState>, mode: DynamicColor) -> Result<(), String> {
    let mut config = state.config();
    config.ui.dynamic_color = mode;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Hi-Fi Rack options (Track 9.5). The whole section is written at once; the
/// stored (clamped) value is returned so the UI can reconcile.
#[tauri::command]
pub fn set_rack_settings(
    state: State<'_, AppState>,
    settings: RackConfig,
) -> Result<RackConfig, String> {
    let mut config = state.config();
    config.rack = settings.clamped();
    let stored = config.rack.clone();
    config.save()?;
    state.set_config(config);
    Ok(stored)
}

/// Glass's material and tint (TA-D3). The whole section is written at once and the
/// clamped value comes back, as with the Rack's.
#[tauri::command]
pub fn set_glass_settings(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
    settings: GlassConfig,
) -> Result<GlassConfig, String> {
    let mut config = state.config();
    config.glass = settings.clamped();
    let stored = config.glass.clone();
    config.save()?;
    crate::material::apply(&window, &config);
    state.set_config(config);
    Ok(stored)
}

/// Whether Glass can be offered here and would show its material now; changes arrive as
/// `window_material`.
#[tauri::command(async)]
pub fn get_window_material() -> crate::material::WindowMaterial {
    crate::material::current()
}

/// Glass's wallpaper on Linux: which picture (for its address) and where the window lies on it, or
/// null without one. Changes come as `wallpaper` and `wallpaper_place`. A sync command: GTK.
#[tauri::command]
pub fn get_wallpaper() -> Option<serde_json::Value> {
    #[cfg(target_os = "linux")]
    return serde_json::to_value(crate::linux::wallpaper::current()?).ok();
    #[cfg(not(target_os = "linux"))]
    None
}

/// Lets the user choose a picture in place of the desktop's wallpaper (Linux). Returns whether one
/// was chosen. Rust reads it; the webview never asks for a file by its path.
#[tauri::command]
pub async fn pick_wallpaper(app: tauri::AppHandle) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().add_filter(
        "JPEG / PNG / WebP",
        &["jpg", "jpeg", "png", "webp", "JPG", "JPEG", "PNG"],
    );
    if let Some(window) = app.get_webview_window("main") {
        dialog = dialog.set_parent(&window);
    }
    let (reply, answer) = tokio::sync::oneshot::channel();
    dialog.pick_file(move |choice| {
        let _ = reply.send(choice.and_then(|path| path.into_path().ok()));
    });
    let Some(picture) = answer.await.ok().flatten() else {
        return Ok(false);
    };
    set_wallpaper(&app, picture.to_string_lossy().into_owned()).await?;
    Ok(true)
}

/// Back to the desktop's wallpaper.
#[tauri::command]
pub async fn clear_wallpaper(app: tauri::AppHandle) -> Result<(), String> {
    set_wallpaper(&app, String::new()).await
}

/// On the main thread, like every config writer.
async fn set_wallpaper(app: &tauri::AppHandle, picture: String) -> Result<(), String> {
    let handle = app.clone();
    let (reply, answer) = tokio::sync::oneshot::channel();
    app.run_on_main_thread(move || {
        let state = handle.state::<AppState>();
        let mut config = state.config();
        config.linux.wallpaper = picture;
        let saved = config.save();
        if saved.is_ok() {
            state.set_config(config);
            #[cfg(target_os = "linux")]
            crate::linux::wallpaper::reload(&handle);
        }
        let _ = reply.send(saved);
    })
    .map_err(|e| e.to_string())?;
    answer.await.map_err(|e| e.to_string())?
}

/// Start or stop the Rack level meters (RK-D7). While enabled, the current
/// engine's tap measures written audio and `level_frame` is emitted ~30 Hz.
/// The tap is re-enabled every tick so an engine rebuilt after re-login is
/// picked up.
#[tauri::command]
pub fn set_level_meter(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<(), String> {
    use tauri::Manager;
    if enabled {
        let mut gate = crate::meter::SilenceGate::default();
        state.meter.start(move || {
            let state = app.state::<AppState>();
            let Some(player) = state.player() else {
                return false;
            };
            let tap = player.engine.level_tap();
            if !tap.is_enabled() {
                tap.set_enabled(true);
            }
            let frame = tap.read();
            if gate.admit(&frame) {
                let dto = crate::meter::LevelFrameDto::from(frame);
                crate::perf::emit_counted(&app, crate::meter::LEVEL_FRAME_EVENT, dto);
            }
            !gate.idle()
        });
    } else {
        state.meter.stop();
        if let Some(player) = state.player() {
            player.engine.level_tap().set_enabled(false);
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_queue_width(state: State<'_, AppState>, px: u32) -> Result<(), String> {
    let mut config = state.config();
    config.ui.queue_width = clamp_queue_width(px);
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_mini_mode(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
    active: bool,
) -> Result<(), String> {
    let current = state.pre_mini();
    // Idempotent (spec §5.3): a repeated enter keeps the original stash.
    if active && current.is_some() {
        return Ok(());
    }
    // The stash changes only after the window op succeeds (window::mini_stash_after):
    // a failed op leaves it authoritative, so a retry re-attempts the resize and
    // close-while-mini still persists the full geometry (MP-D7).
    let next = if active {
        let geometry = crate::window::read_geometry(&window).map_err(|e| e.to_string())?;
        crate::window::mini_stash_after(true, current, Some(geometry), || {
            crate::window::enter_mini(&window, geometry)
        })
        .map_err(|e| e.to_string())?
    } else {
        crate::window::mini_stash_after(false, current, None, || {
            crate::window::exit_mini(&window, current)
        })
        .map_err(|e| e.to_string())?
    };
    match next {
        Some(geometry) => state.set_pre_mini(geometry),
        None => {
            state.take_pre_mini();
        }
    }
    // The mini player runs at 100 %; the full window gets the stored zoom back.
    let zoom = if active {
        crate::config::ZOOM_DEFAULT
    } else {
        crate::config::clamp_zoom(state.config().ui.zoom)
    };
    crate::window::apply_zoom(&window, zoom);
    Ok(())
}

#[tauri::command]
pub fn set_start_in_mini(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.start_in_mini = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_oneko(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.oneko = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_catjam(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.catjam = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_catjam_coat(state: State<'_, AppState>, coat: CatjamCoat) -> Result<(), String> {
    let mut config = state.config();
    config.ui.catjam_coat = coat;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Stores the UI language (`"system"` or a catalog code). The UI applies it
/// and reports the resolved code through `set_shell_language`.
#[tauri::command]
pub fn set_language(state: State<'_, AppState>, language: String) -> Result<(), String> {
    if !crate::config::valid_language(&language) {
        return Err(format!("invalid language: {language}"));
    }
    let mut config = state.config();
    config.ui.language = language;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// The language the UI resolved: relabels the tray menu and the taskbar
/// buttons (spec §10.1). Not persisted; returns the code now in effect
/// (English when the shell has no text for `code`).
#[tauri::command]
pub fn set_shell_language(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    code: String,
) -> &'static str {
    let applied = crate::shell_text::set_language(&code);
    state.relabel_tray();
    crate::thumbbar::refresh_text(&app);
    applied
}

/// Stores the interface zoom (80–150 %, steps of 10) and applies it unless
/// the mini player is showing (it stays at 100 %). Returns what was stored.
#[tauri::command]
pub fn set_zoom(
    state: State<'_, AppState>,
    window: tauri::WebviewWindow,
    percent: u32,
) -> Result<u32, String> {
    let mut config = state.config();
    config.ui.zoom = crate::config::clamp_zoom(percent);
    let stored = config.ui.zoom;
    config.save()?;
    state.set_config(config);
    if state.pre_mini().is_none() {
        crate::window::apply_zoom(&window, stored);
    }
    Ok(stored)
}

/// Stores the cat's size clamped to 100–200 % and returns what was stored.
#[tauri::command]
pub fn set_catjam_scale(state: State<'_, AppState>, percent: u32) -> Result<u32, String> {
    let mut config = state.config();
    config.ui.catjam_scale = clamp_catjam_scale(percent);
    let stored = config.ui.catjam_scale;
    config.save()?;
    state.set_config(config);
    Ok(stored)
}

/// CatJam: analyze the playing audio for beats (`beat` events) while the
/// jamming cat is mounted and the window visible. Kept on `AppState` so an engine rebuilt after
/// re-login starts with the same setting.
#[tauri::command]
pub fn set_beat_tracking(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    state.set_beat_tracking(enabled);
    Ok(())
}

/// The end-of-track sleep timer needs every position tick, including while
/// the window is hidden (`position_feed`). Not persisted: a restart disarms
/// the timer.
#[tauri::command]
pub fn set_position_feed_live(app: tauri::AppHandle, live: bool) {
    crate::position_feed::set_live(&app, live);
}

#[tauri::command]
pub fn set_hover_panels(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.hover_panels = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_row_separators(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.row_separators = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_player_bar_style(state: State<'_, AppState>, style: PanelStyle) -> Result<(), String> {
    let mut config = state.config();
    config.ui.player_bar_style = style;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_queue_style(state: State<'_, AppState>, style: PanelStyle) -> Result<(), String> {
    let mut config = state.config();
    config.ui.queue_style = style;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_smtc(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.integrations.smtc = enabled;
    config.save()?;
    state.set_config(config);
    if let Some(session) = state.media.lock().unwrap().as_ref() {
        session.set_enabled(enabled);
    }
    Ok(())
}

#[tauri::command]
pub fn set_discord(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.integrations.discord = enabled;
    config.save()?;
    state.set_config(config);
    if let Some(service) = state.discord.lock().unwrap().as_ref() {
        service.set_enabled(enabled);
    }
    Ok(())
}

#[tauri::command]
pub fn set_close_to_tray(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.ui.close_to_tray = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

/// Bind (or clear, with an empty accelerator) one global hotkey. `replace`
/// names another action whose conflicting binding is cleared in the same
/// mutation (the Settings reassign flow). Registration failures restore the
/// previous config and binding, then surface an error.
#[tauri::command(async)]
pub fn set_hotkey(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    action: String,
    accelerator: String,
    replace: Option<String>,
) -> Result<(), String> {
    crate::hotkeys::with_mutation_lock(|| {
        if !crate::hotkeys::is_action(&action) {
            return Err(format!("unknown hotkey action: {action}"));
        }
        let accelerator = accelerator.trim().to_string();
        if !accelerator.is_empty() {
            crate::hotkeys::parse(&accelerator)?;
        }
        let previous = state.config();
        let mut next = previous.clone();
        crate::hotkeys::apply_binding(
            &mut next.hotkeys,
            &action,
            &accelerator,
            replace.as_deref(),
        )?;
        next.save()?;
        state.set_config(next.clone());
        if let Err(e) = crate::hotkeys::register_all(&app, &next.hotkeys) {
            let _ = previous.save();
            state.set_config(previous.clone());
            let _ = crate::hotkeys::register_all(&app, &previous.hotkeys);
            return Err(e);
        }
        Ok(())
    })
}

#[tauri::command(async)]
pub fn set_hotkey_capture(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    active: bool,
) -> Result<(), String> {
    crate::hotkeys::with_mutation_lock(|| {
        let config = state.config();
        crate::hotkeys::set_capture(&app, &config.hotkeys, active)
    })
}

/// How global hotkeys work here (LX-D6). In a Wayland session the first call asks the
/// desktop's portal, for 5 s at most. Changes follow as `hotkey_status` events.
#[tauri::command]
pub async fn get_hotkey_status() -> crate::hotkeys::HotkeyStatus {
    #[cfg(target_os = "linux")]
    if !crate::hotkeys::is_direct() {
        return crate::linux::shortcuts::status().await;
    }
    crate::hotkeys::HotkeyStatus::direct()
}

/// Asks the desktop to take OxiTide's hotkeys; its own dialog chooses the keys. Returns at
/// once: the answer is a `hotkey_status` event.
#[tauri::command(async)]
pub fn set_up_portal_hotkeys(app: tauri::AppHandle) {
    #[cfg(target_os = "linux")]
    if !crate::hotkeys::is_direct() {
        crate::linux::shortcuts::set_up(&app);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

/// Opens the desktop's dialog to change the keys (portal version 2).
#[tauri::command]
pub async fn change_portal_hotkeys() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    return crate::linux::shortcuts::change().await;
    #[cfg(not(target_os = "linux"))]
    Err("no portal on this platform".into())
}

#[tauri::command]
pub fn set_cache_max_size_mb(state: State<'_, AppState>, mb: u64) -> Result<(), String> {
    require_cache(&state)?.set_max_bytes(mb.saturating_mul(1024 * 1024));
    let mut config = state.config();
    config.cache.max_size_mb = mb;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn set_cache_clear_on_exit(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.cache.clear_on_exit = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

#[tauri::command]
pub fn get_remote_status(app: tauri::AppHandle) -> crate::remote::host::RemoteStatusDto {
    crate::remote::host::status(&app)
}

/// Turn the phone remote on or off (persisted). Enabling reports a bind
/// failure through the status rather than an error.
#[tauri::command]
pub async fn set_remote_enabled(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<crate::remote::host::RemoteStatusDto, String> {
    let mut config = state.config();
    config.remote.enabled = enabled;
    config.save()?;
    state.set_config(config);
    if enabled {
        let _ = crate::remote::host::start(&app).await;
    } else {
        crate::remote::host::stop(&app).await;
    }
    Ok(crate::remote::host::status(&app))
}

/// Port, QR interface, and the approval switch. A port change restarts a
/// running server.
#[tauri::command]
pub async fn set_remote_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    port: u16,
    interface: String,
    approve_new_devices: bool,
) -> Result<crate::remote::host::RemoteStatusDto, String> {
    let mut config = state.config();
    let port = crate::config::clamp_remote_port(port);
    let restart = config.remote.port != port && state.remote().is_some();
    config.remote.port = port;
    config.remote.interface = interface.trim().to_string();
    config.remote.approve_new_devices = approve_new_devices;
    config.save()?;
    state.set_config(config);
    if let Some(service) = state.remote() {
        service.set_approve_new_devices(approve_new_devices);
    }
    if restart {
        crate::remote::host::stop(&app).await;
        let _ = crate::remote::host::start(&app).await;
    }
    let status = crate::remote::host::status(&app);
    crate::remote::host::emit_status(&app);
    Ok(status)
}

#[tauri::command]
pub fn begin_remote_pairing(
    app: tauri::AppHandle,
) -> Result<crate::remote::host::PairingDto, String> {
    let pairing = crate::remote::host::begin_pairing(&app)?;
    crate::remote::host::emit_status(&app);
    Ok(pairing)
}

#[tauri::command]
pub fn cancel_remote_pairing(app: tauri::AppHandle, state: State<'_, AppState>) {
    if let Some(service) = state.remote() {
        service.cancel_pairing();
    }
    crate::remote::host::emit_status(&app);
}

#[tauri::command]
pub fn list_remote_devices(app: tauri::AppHandle) -> Vec<crate::remote::host::RemoteDeviceDto> {
    crate::remote::host::list_devices(&app)
}

/// Rename a paired phone (shown in Settings only).
#[tauri::command]
pub fn rename_remote_device(app: tauri::AppHandle, id: String, name: String) -> Result<(), String> {
    crate::remote::host::rename_device(&app, &id, &name)
}

#[tauri::command]
pub fn revoke_remote_device(app: tauri::AppHandle, id: String) -> Result<(), String> {
    crate::remote::host::revoke_device(&app, &id)
}

/// Approve or decline a waiting phone. `false` when the request is gone.
#[tauri::command]
pub fn resolve_remote_pair_request(
    state: State<'_, AppState>,
    id: String,
    approve: bool,
) -> Result<bool, String> {
    let service = state
        .remote()
        .ok_or_else(|| "the phone remote is off".to_string())?;
    Ok(service.resolve_pair_request(&id, approve))
}

/// Failures propagate so the UI keeps its current colors instead of resetting
/// to brand teal (spec §5.2).
#[tauri::command]
pub async fn analyze_cover(
    state: State<'_, AppState>,
    uuid: ArtRef,
    theme: crate::palette::Room,
    ground: Option<crate::palette::Ground>,
) -> Result<PaletteDto, String> {
    let Some(service) = state.artwork() else {
        return Err("artwork service unavailable".into());
    };
    let scene = crate::palette::Scene {
        room: theme,
        ground: ground.unwrap_or_default(),
    };
    service.palette(&uuid, scene).await.map(PaletteDto::from)
}

/// Whether the window runs undecorated with the UI's own caption buttons.
#[tauri::command]
pub fn get_custom_titlebar() -> bool {
    crate::titlebar::custom()
}

/// Where the UI's maximize button is, for the Snap Layouts overlay; `None`
/// hides the overlay. A sync command, so it runs on the main thread.
#[tauri::command]
pub fn set_snap_target(target: Option<crate::titlebar::SnapTarget>) {
    crate::titlebar::set_target(target);
}

#[tauri::command]
pub fn get_update_support(state: State<'_, AppState>) -> crate::updater::UpdateSupport {
    crate::updater::support(state.config().updates.check_on_start)
}

#[tauri::command]
pub async fn check_for_update(
    app: tauri::AppHandle,
) -> Result<Option<crate::updater::UpdateInfo>, String> {
    crate::updater::check(&app).await
}

/// Download the found update in the background (progress: `update_progress`).
#[tauri::command]
pub async fn download_update(app: tauri::AppHandle) -> Result<(), String> {
    crate::updater::download(&app).await
}

#[tauri::command]
pub fn cancel_update_download(state: State<'_, AppState>) {
    crate::updater::cancel_download(&state);
}

/// Install the downloaded update and restart; `resume` continues playback in
/// the relaunched build.
#[tauri::command]
pub async fn install_update(app: tauri::AppHandle, resume: bool) -> Result<(), String> {
    crate::updater::install(&app, resume).await
}

/// The found update and its phase, so a page reload picks the badge up again.
#[tauri::command]
pub fn get_update_status(state: State<'_, AppState>) -> crate::updater::UpdateStatus {
    crate::updater::status(&state)
}

#[tauri::command]
pub fn skip_update(state: State<'_, AppState>, version: String) -> Result<(), String> {
    crate::updater::skip(&state, &version)
}

/// What's new on this start (decided at launch; `None` once shown).
#[tauri::command]
pub fn get_whats_new(state: State<'_, AppState>) -> Option<crate::update_state::WhatsNew> {
    state
        .whats_new
        .lock()
        .unwrap()
        .clone()
        .filter(|w| w.mode != crate::update_state::WhatsNewMode::None)
}

/// The notes of the running version have shown: remember it.
#[tauri::command]
pub fn mark_notes_seen(state: State<'_, AppState>) -> Result<(), String> {
    *state.whats_new.lock().unwrap() = None;
    crate::update_state::update(|s| s.notes_seen = Some(env!("CARGO_PKG_VERSION").to_string()))
}

/// Whether this start follows an install that asked to continue playback.
/// True for the first call only.
#[tauri::command]
pub fn take_update_resume() -> bool {
    crate::updater::take_resume()
}

#[tauri::command]
pub fn set_update_check_on_start(state: State<'_, AppState>, enabled: bool) -> Result<(), String> {
    let mut config = state.config();
    config.updates.check_on_start = enabled;
    config.save()?;
    state.set_config(config);
    Ok(())
}

// ---- Going back from 2.0 (1.2.1): the gate app's commands (`going_back.rs`) ----

/// What OxiTide 2.0 left in the data root, for the going-back page.
#[tauri::command]
pub fn get_going_back(gate: State<'_, crate::going_back::Gate>) -> crate::going_back::GoingBackDto {
    gate.dto()
}

/// Put the 1.x copy back or start fresh, then restart into 1.x. Renames and
/// checked copies; a failure keeps the journal, so trying again continues.
#[tauri::command(async)]
pub fn going_back_apply(
    app: tauri::AppHandle,
    gate: State<'_, crate::going_back::Gate>,
    choice: crate::going_back::Choice,
) -> Result<(), String> {
    gate.apply(choice)?;
    app.request_restart();
    Ok(())
}

#[tauri::command]
pub fn going_back_quit(app: tauri::AppHandle) {
    app.exit(0);
}

#[tauri::command]
pub fn get_logs_dir() -> String {
    crate::config::logs_dir()
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

#[tauri::command]
pub fn open_logs_folder(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    let dir = crate::config::logs_dir().ok_or_else(|| "no logs directory available".to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    app.opener()
        .open_path(dir.display().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

/// A page that failed to draw (`RoutedPage`'s boundary) writes the error to
/// the log, where Copy diagnostics' "Recent problems" picks it up: a webview
/// exception otherwise leaves no trace in a report (issue #10).
#[tauri::command(async)]
pub fn log_page_error(page: String, message: String) {
    // One bounded line: "Recent problems" reads the log line by line.
    let page: String = page.chars().take(80).collect();
    let message: String = message.chars().take(2000).collect();
    let message = message.replace(['\r', '\n'], " | ");
    tracing::error!("page {page} failed to draw: {message}");
}

/// The preview's field log (`field_log.rs`): whether it runs, and its folder.
#[tauri::command(async)]
pub fn field_log_status() -> crate::field_log::FieldLogStatus {
    crate::field_log::status()
}

/// A batch of UI rows (long frames, script errors, slow or failed commands,
/// route changes) for the field log; returns how many were kept. Unknown
/// kinds and fields are dropped there, and text is redacted.
#[tauri::command(async)]
pub fn field_ui_events(events: Vec<serde_json::Value>) -> usize {
    crate::field_log::ui_events(&events)
}

/// "Mark a problem" (shortcut or Settings): pins this moment in the field
/// log and returns the marker's id for its note; `None` when the log is off.
#[tauri::command(async)]
pub fn field_marker_begin(source: String, route: Option<String>) -> Option<u64> {
    crate::field_log::begin_marker(&source, route.as_deref())
}

/// The optional note for a marker `field_marker_begin` (or the tray) made.
#[tauri::command(async)]
pub fn field_marker_note(id: u64, note: String) {
    crate::field_log::marker_note(id, &note);
}

/// Settings → Troubleshooting → Copy diagnostics: a redacted plain-text report
/// (`diagnostics.rs`). Async: it reads the log and runs `ver` on Windows.
#[tauri::command(async)]
pub fn get_diagnostics(state: State<'_, AppState>) -> Result<String, String> {
    use crate::diagnostics::{self, Audio, Inputs};
    let config = state.config();
    let audio = state.player().map(|player| {
        let playback = player.engine.state();
        let status = player.engine.audio_status();
        let device = match config.audio.output_device.as_str() {
            "" => "system default".to_string(),
            id if oxitide_audio::output::is_asio_device(id) => "an ASIO driver".to_string(),
            _ => "a selected device".to_string(),
        };
        let stream = playback.stream.as_ref().map(|s| {
            let codec = s.codec.as_deref().unwrap_or("unknown codec");
            let bitrate = s
                .bitrate_kbps
                .map(|kbps| format!(", {kbps} kbps"))
                .unwrap_or_default();
            format!(
                "{codec} {:.1} kHz / {}-bit, {} ch{bitrate}",
                s.sample_rate as f64 / 1000.0,
                s.bit_depth,
                s.channels
            )
        });
        Audio {
            output: format!("{:?}", status.mode),
            device,
            bit_perfect: status.bit_perfect,
            notice: status.notice,
            quality: format!("{:?}", playback.preferred_quality),
            stream,
            dsp_stages: playback.dsp_stages.clone(),
            underruns: player.engine.underrun_count(),
        }
    });
    let inputs = Inputs {
        version: env!("CARGO_PKG_VERSION").to_string(),
        debug_build: cfg!(debug_assertions),
        os: diagnostics::os_description(),
        webview: tauri::webview_version().unwrap_or_else(|_| "unknown".into()),
        signed_in: audio.is_some(),
        audio,
        switches: vec![
            // The selected device's own mode (each device keeps one).
            (
                "Exclusive mode",
                config.audio.mode_for(&config.audio.output_device) == OutputMode::Exclusive,
            ),
            ("Media controls", config.integrations.smtc),
            ("Discord", config.integrations.discord),
            ("Last.fm", config.scrobbling.lastfm_enabled),
            ("ListenBrainz", config.scrobbling.listenbrainz_enabled),
            ("Phone remote", config.remote.enabled),
            ("History", config.history.enabled),
            ("Close to tray", config.ui.close_to_tray),
            ("Block explicit", config.content.block_explicit),
            ("Block AI", config.content.block_ai),
            ("Update check on start", config.updates.check_on_start),
        ],
        ui: format!("{:?}, {:?} theme", config.ui.mode, config.ui.theme),
        material: crate::material::summary(),
        recent_problems: diagnostics::recent_problems_from_logs(),
    };
    Ok(diagnostics::report(&inputs))
}

/// Settings → Connections → TIDAL Connect (TC-D9). `cast_log` is the effective value.
/// `NOT_EXPOSED`.
#[tauri::command]
pub fn get_connect_settings(
    state: State<'_, AppState>,
) -> Result<crate::cast::ConnectSettingsDto, String> {
    Ok(crate::cast::ConnectSettingsDto::from_config(
        &state.config().connect,
    ))
}

/// A config writer for the whole `[connect]` section (setting the log stores the choice).
/// Turning *Show Connect devices* off ends a running browse; the log's switch applies at
/// once. `NOT_EXPOSED`.
#[tauri::command]
pub fn set_connect_settings(
    state: State<'_, AppState>,
    settings: crate::cast::ConnectSettingsDto,
) -> Result<(), String> {
    let mut config = state.config();
    settings.apply(&mut config.connect);
    config.save()?;
    let cast_log = config.connect.cast_log_enabled();
    state.set_config(config);
    state.cast.log.set_enabled(cast_log);
    if !settings.show_devices {
        state.cast.discovery.stop();
    }
    Ok(())
}

/// The known devices (TC-D8), newest use first. Async: the first call reads
/// `cast_devices.json`. `NOT_EXPOSED`.
#[tauri::command(async)]
pub fn get_known_cast_devices(
    state: State<'_, AppState>,
) -> Result<Vec<crate::cast::KnownCastDeviceDto>, String> {
    Ok(state.cast.known.dtos())
}

/// Settings' *Forget* on a known device: a config writer (`cast_devices.json`), ordered
/// with the other settings. `NOT_EXPOSED`.
#[tauri::command]
pub fn forget_cast_device(state: State<'_, AppState>, device_id: String) -> Result<(), String> {
    state.cast.known.forget(&device_id)
}

/// *Copy cast report*: the last 7 days of the cast log as plain text (spec §8). Async:
/// it reads the log and runs `ver` on Windows. `NOT_EXPOSED`.
#[tauri::command(async)]
pub fn get_cast_report(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.cast.log.report())
}

/// The Connect devices on the LAN (TC-D8). With *Show Connect devices* off: `[]` at once
/// and no socket. Otherwise starts a browse of up to 5 s (or joins the running one) and
/// returns the list so far; `cast_devices_changed` carries the whole list on each
/// change while it runs. No UI caller yet (the output menus come with the adapter).
/// `NOT_EXPOSED`.
#[tauri::command]
pub async fn get_cast_devices(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<crate::cast::CastDeviceDto>, String> {
    let show_devices = state.config().connect.show_devices;
    crate::cast::cast_devices(show_devices, &state.cast.discovery, move |list| {
        let _ = app.emit(crate::cast::DEVICES_CHANGED_EVENT, list);
    })
}

/// The picker closed: end the running browse and its socket. `NOT_EXPOSED`.
#[tauri::command]
pub fn stop_cast_discovery(state: State<'_, AppState>) {
    state.cast.discovery.stop();
}

/// Cast the queue to a device (TC-D13): returns once the device plays (or holds, paused)
/// the queue from the current item and position. Errors are `<code>: <message>` with the
/// codes `nothing_to_cast`, `devices_off`, `signed_out`, `not_found`,
/// `certificate_rejected`, `already_casting`, `connect_changed`, else `failed` (or the
/// adapter's end reason); none of them is also raised as a notice. While another device
/// casts, this switches (T66: that cast stops, this one starts where it was);
/// `already_casting` only while a cast connects or stops; the device being cast to is a
/// no-op. `NOT_EXPOSED` (the phone's is `remote_cast_to`).
#[tauri::command]
pub async fn cast_to(state: State<'_, AppState>, device_id: String) -> Result<(), String> {
    let hint = state.cast.name_hint(&device_id);
    state
        .cast
        .controller
        .cast_to(
            crate::cast::app::context(&state),
            device_id,
            hint,
            crate::cast::log::StartedBy::Desktop,
        )
        .await
}

/// *Stop*: the PC takes the queue back, paused on the device's item and position
/// (TC-D13); `keepPlaying` leaves the device playing instead (TC-D3). Async per the
/// shapes; it returns without waiting for the device. `NOT_EXPOSED`.
#[tauri::command]
pub async fn stop_cast(state: State<'_, AppState>, keep_playing: bool) -> Result<(), String> {
    let reason = if keep_playing {
        crate::cast::log::StopReason::LeftPlaying
    } else {
        crate::cast::log::StopReason::User
    };
    state.cast.controller.stop(keep_playing, reason);
    Ok(())
}

/// The cast's status for a page that loads or reloads (with an unanswered reattach
/// offer). `NOT_EXPOSED`.
#[tauri::command(async)]
pub fn get_cast_status(
    state: State<'_, AppState>,
) -> Result<crate::cast::controller::CastStatusDto, String> {
    Ok(state.cast.controller.status())
}

/// The reattach banner's answer (TC-D11): *Reconnect* rejoins the device's session and
/// follows it; *Stop it* ends that session and deletes its queue. `NOT_EXPOSED`.
#[tauri::command]
pub async fn cast_reattach(state: State<'_, AppState>, reconnect: bool) -> Result<(), String> {
    state
        .cast
        .controller
        .reattach(crate::cast::app::context(&state), reconnect)
        .await
}

/// The quit dialog's answer (TC-D3): `stop` / `leave` quit after doing so, `cancel`
/// stays; `remember` ("Don't ask again") sets *When I quit while casting*. Sync: a config
/// writer, ordered with the other settings. `NOT_EXPOSED`.
#[tauri::command]
pub fn answer_cast_quit(
    app: tauri::AppHandle,
    choice: crate::cast::controller::QuitChoice,
    remember: bool,
) -> Result<(), String> {
    crate::cast::app::answer(&app, choice, remember)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use async_trait::async_trait;
    use oxitide_core::{
        AlbumSort, FavoriteRefs, Favorites, Metadata, Playback, Quality, Resolved, Search,
        SortDirection, SourceKind, SourceState, SourceStatus, TrackSort,
    };
    use oxitide_tidal::token_store::MemoryStore;
    use tokio::sync::Notify;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    /// Commands allowed to run on the main thread (Track 13, EF-D6). A plain
    /// `#[tauri::command] pub fn` blocks the window's message loop while it
    /// runs; these stay sync on purpose, because sync commands run in arrival
    /// order:
    /// - transport and queue edits (play, add, reorder, volume…) must apply
    ///   in the order the user made them;
    /// - settings do a read-modify-write of the whole config, so two
    ///   concurrent saves could drop one of them;
    /// - window/titlebar, auth-flow and perf hooks are trivial or main-thread
    ///   by nature.
    ///
    /// Anything that blocks (disk scans, device enumeration, CPU work, long
    /// waits) and does not depend on ordering belongs in `async` instead.
    const SYNC_COMMANDS: &[&str] = &[
        "auth_begin",
        "auth_take_result",
        "auth_status",
        "auth_logout",
        "get_keyring_status",
        // Writes `migration.json` (read-modify-write of one small file): kept in
        // call order like the config writers, so a dismissal is never lost to a
        // concurrent one.
        "dismiss_migration_notice",
        // A memory read of the source registry (no I/O).
        "get_sources",
        // A memory read of the registry and the onboarding marker (no I/O).
        "get_app_gate",
        // A build constant (the identity's scheme registration).
        "auth_deep_link_available",
        // A memory read of the library's state and the sources (no file is read).
        "get_notices",
        // A config writer: the onboarding marker is saved with the rest of `[ui]`.
        "finish_onboarding",
        // A config writer (read-modify-write of the whole config) and the source's flag.
        "local_prefer_folder_art",
        // The looked-up pictures' settings (V2-D44): config writers (read-modify-write of
        // the whole config) that then wake the job, one short lock.
        "local_fetch_artist_pictures",
        "local_fetch_missing_covers",
        // The analysis settings (V2-D28): config writers (read-modify-write of the whole
        // config) that then wake the job, one short lock.
        "local_analysis",
        "local_analysis_pause_while_playing",
        "local_analysis_tracks_at_once",
        // A drive's mark to be read beside playback (M6 T51): a config writer
        // (read-modify-write of the whole config, beside the other `[local]` writers) that
        // checks the folders in memory and then wakes the job, one short lock. No OS query.
        "local_read_beside_playback",
        // The mixes' day start hour (V2-D15): a config writer (read-modify-write of the
        // whole config) that then asks the mixes thread for a pass, one short lock.
        "local_mixes_day_start",
        // Source config writers: read-modify-write of the whole config, like
        // every other setting.
        "set_source_enabled",
        "set_source_order",
        "set_default_source",
        "get_scrobble_status",
        "lastfm_cancel_auth",
        "lastfm_disconnect",
        "listenbrainz_disconnect",
        "set_scrobble_enabled",
        "open_external",
        "play_tracks",
        "play_pause",
        "next",
        "prev",
        "seek",
        "set_volume",
        "fade_and_pause",
        "set_history_enabled",
        "set_history_max_entries",
        "set_block_explicit",
        "set_block_ai",
        "set_show_labels",
        "set_shuffle",
        "set_repeat",
        // A config writer; turning it off removes queue items, ordered with
        // the user's own queue edits.
        "set_autoplay",
        "queue_reorder",
        "queue_remove",
        "queue_clear",
        "retry",
        "queue_add",
        // Queue edit: ordered after the play whose revision it checks.
        "queue_extend_context",
        "queue_play_next",
        "queue_insert",
        "restore_session",
        "set_play_source",
        "clear_session",
        "perf_mark",
        "perf_quit",
        // Window calls belong on the main thread.
        "perf_close_window",
        "get_perf_snapshot",
        "perf_submit_ui_metrics",
        "perf_queue_build",
        "set_output_device",
        // Output picker config writers (one also reopens the output).
        "set_device_mode",
        "set_device_prefs",
        "set_device_icons",
        "move_device_prefs",
        "set_preferred_quality",
        "set_exclusive_fallback",
        "set_exclusive_volume_warning",
        "set_dsp_settings",
        "get_config",
        "get_audio_status",
        "get_cache_status",
        "set_allow_fallback",
        "set_quality_display",
        "set_search_scope",
        // In-app shortcut config writers (UP-D2).
        "set_shortcut",
        "reset_shortcuts",
        "set_ui_mode",
        "set_theme",
        "set_instrument_tone",
        "set_typeface",
        "set_custom_typeface",
        "set_density",
        "set_cover_shape",
        "set_dynamic_color",
        "set_accent",
        "set_accent_custom",
        // GTK: main thread only.
        "get_wallpaper",
        "set_color_source",
        "set_rack_settings",
        "set_glass_settings",
        "set_level_meter",
        "set_queue_width",
        "set_mini_mode",
        "set_start_in_mini",
        "set_oneko",
        "set_catjam",
        "set_catjam_coat",
        "set_catjam_scale",
        // A config writer (read-modify-write of the whole config).
        "set_language",
        // A config writer plus one webview call, ordered with mini enter/exit.
        "set_zoom",
        // Tray menu relabels are cheap and must keep the order of switches.
        "set_shell_language",
        // An atomic store plus one engine call; ordered with CatJam's mount
        // and unmount so a quick remount cannot end with tracking off.
        "set_beat_tracking",
        // An atomic store, ordered with the sleep timer's arm and cancel.
        "set_position_feed_live",
        "set_hover_panels",
        "set_row_separators",
        "set_sidebar_record_size",
        "set_sidebar_record_fade",
        "set_grain",
        "set_panel_glass",
        "set_player_bar_style",
        "set_queue_style",
        "set_smtc",
        "set_discord",
        "set_close_to_tray",
        "set_cache_max_size_mb",
        "set_cache_clear_on_exit",
        // A config writer; its check creates the folder and writes one probe
        // file, which is quick on a local disk.
        "set_cache_dir",
        "get_config_problem",
        "open_config_folder",
        "get_remote_status",
        "begin_remote_pairing",
        "cancel_remote_pairing",
        "list_remote_devices",
        "rename_remote_device",
        "revoke_remote_device",
        "resolve_remote_pair_request",
        "get_custom_titlebar",
        "set_snap_target",
        "get_update_support",
        "set_update_check_on_start",
        // Update bookkeeping: a lock read or a tiny JSON write each, ordered
        // with the clicks that make them (skip, then a re-check).
        "cancel_update_download",
        "get_update_status",
        "skip_update",
        "get_whats_new",
        "mark_notes_seen",
        // Reads and deletes one small file, once per start.
        "take_update_resume",
        // The going-back gate (1.2.1): a lock read, and a quit.
        "get_going_back",
        "going_back_quit",
        "get_logs_dir",
        "open_logs_folder",
        // TIDAL Connect (M6b T57). A memory read of `[connect]`, like `get_config`.
        "get_connect_settings",
        // Config writers: a read-modify-write of the whole config, and of
        // `cast_devices.json` (a few hundred bytes), ordered with the other settings.
        "set_connect_settings",
        "forget_cast_device",
        // One short lock that ends the browse task (no I/O); the picker's close is
        // ordered after its open.
        "stop_cast_discovery",
        // The quit dialog's answer (M6b T63): a config writer when "Don't ask again" is
        // ticked, and the quit itself; the device's stop runs on its own thread.
        "answer_cast_quit",
    ];

    /// Names of the plain (main-thread) `#[tauri::command] pub fn`s in `source`.
    fn sync_commands(source: &str) -> Vec<String> {
        let lines: Vec<&str> = source.lines().map(str::trim).collect();
        let mut names = Vec::new();
        for (i, line) in lines.iter().enumerate() {
            if *line != "#[tauri::command]" {
                continue;
            }
            let next = lines[i + 1..]
                .iter()
                .find(|l| !l.starts_with("#[") && !l.starts_with("///") && !l.is_empty());
            if let Some(name) = next.and_then(|l| l.strip_prefix("pub fn ")) {
                names.push(name.split(['(', '<']).next().unwrap_or("").to_string());
            }
        }
        names
    }

    #[test]
    fn device_prefs_patches_follow_the_picker_rules() {
        let mut audio = crate::config::AudioConfig {
            output_device: "dac".into(),
            ..Default::default()
        };
        let hide = |hidden| DevicePrefsPatch {
            hidden: Some(hidden),
            ..Default::default()
        };
        assert!(
            apply_device_prefs(&mut audio, "dac", hide(true)).is_err(),
            "the selected device can't hide"
        );
        assert!(
            apply_device_prefs(&mut audio, "", DevicePrefsPatch::default()).is_err(),
            "System default has none"
        );
        apply_device_prefs(&mut audio, "tv", hide(true)).unwrap();
        assert!(audio.devices["tv"].hidden);

        let long = "x".repeat(100);
        apply_device_prefs(
            &mut audio,
            "tv",
            DevicePrefsPatch {
                nickname: Some(format!("  {long} ")),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(audio.devices["tv"].nickname.chars().count(), NICKNAME_MAX);
        apply_device_prefs(
            &mut audio,
            "tv",
            DevicePrefsPatch {
                nickname: Some("   ".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            audio.devices["tv"].nickname, "",
            "an empty nickname brings the device's own name back"
        );

        apply_device_prefs(
            &mut audio,
            "tv",
            DevicePrefsPatch {
                icon: Some("monitor".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(audio.devices["tv"].icon, "monitor");
        apply_device_prefs(
            &mut audio,
            "tv",
            DevicePrefsPatch {
                icon: Some("auto".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(audio.devices["tv"].icon, "");
        assert!(apply_device_prefs(
            &mut audio,
            "tv",
            DevicePrefsPatch {
                icon: Some("rocket".into()),
                ..Default::default()
            }
        )
        .is_err());

        let pin = |pinned| DevicePrefsPatch {
            pinned: Some(pinned),
            ..Default::default()
        };
        apply_device_prefs(&mut audio, "tv", pin(true)).unwrap();
        apply_device_prefs(&mut audio, "dac", pin(true)).unwrap();
        apply_device_prefs(&mut audio, "tv", pin(true)).unwrap();
        assert_eq!(
            audio.pinned,
            vec!["tv".to_string(), "dac".to_string()],
            "pin order, no duplicates"
        );
        apply_device_prefs(&mut audio, "tv", pin(false)).unwrap();
        assert_eq!(audio.pinned, vec!["dac".to_string()]);
    }

    #[test]
    fn every_main_thread_command_is_deliberate() {
        let found = sync_commands(include_str!("commands.rs"));
        let unexpected: Vec<&String> = found
            .iter()
            .filter(|n| !SYNC_COMMANDS.contains(&n.as_str()))
            .collect();
        assert!(
            unexpected.is_empty(),
            "new main-thread commands {unexpected:?}: make them #[tauri::command(async)] or add them to SYNC_COMMANDS with a reason"
        );
        let stale: Vec<&&str> = SYNC_COMMANDS
            .iter()
            .filter(|n| !found.iter().any(|f| f == *n))
            .collect();
        assert!(
            stale.is_empty(),
            "SYNC_COMMANDS lists commands that are no longer sync: {stale:?}"
        );
    }

    #[test]
    fn removal_refuses_the_last_enabled_source_and_an_unknown_key() {
        use oxitide_core::SourceState::Disabled;

        let state = AppState::default();
        let mut config = state.config();
        config.sources.disabled = vec!["local".into()];
        state.set_config(config);
        assert!(
            plan_removal(&state, "tidal").is_err(),
            "the last enabled source"
        );
        assert!(plan_removal(&state, "nowhere").is_err(), "an unknown key");
        assert!(state
            .sources
            .info("tidal")
            .is_some_and(|info| info.state != Disabled));
    }

    #[test]
    fn removing_tidal_signs_out_disables_it_and_leaves_local_enabled() {
        use oxitide_core::SourceState::Disabled;

        let dir = std::env::temp_dir().join(format!("oxitide-remove-tidal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        let saved = dir.join("tidal_session.json");
        std::fs::write(&saved, "{}").expect("a saved login");

        let state = AppState::default();
        plan_removal(&state, "tidal").expect("Local is enabled, so TIDAL may go");
        sign_out(&state, Some(&saved)).expect("signed out");
        assert!(
            !saved.exists(),
            "the saved login is removed, as sign-out does"
        );
        commit_removal(&state, "tidal", |_| Ok(())).expect("the config change");
        assert_eq!(state.sources.info("tidal").expect("TIDAL").state, Disabled);
        assert!(state
            .sources
            .info("local")
            .is_some_and(|info| info.state != Disabled));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_local_releases_the_index_forgets_its_folders_and_disables_it() {
        use oxitide_core::SourceState::Disabled;

        let dir = std::env::temp_dir().join(format!("oxitide-remove-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        let database = dir.join("local.db");

        let state = AppState::default();
        let local = state.sources.local().expect("the registry has Local");
        crate::sources::local::testing::open_without_scanning(&local, &database);
        let mut config = state.config();
        config.local.roots.push(oxitide_local::volume::LibraryRoot {
            volume: oxitide_local::volume::VolumeId::from_stored(
                "linux-uuid:00000000-0000-0000-0000-0000000000f1",
            ),
            path_in_volume: "Music".into(),
            label: None,
        });
        state.set_config(config);

        release_local(&state, &database).expect("released, then deleted");
        assert!(!database.exists(), "local.db is gone");
        commit_removal(&state, "local", |_| Ok(())).expect("the config change");
        assert!(
            state.config().local.roots.is_empty(),
            "the folders are forgotten"
        );
        assert_eq!(state.sources.info("local").expect("Local").state, Disabled);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_prefer_folder_art_setting_is_saved_and_reaches_the_source() {
        let state = AppState::default();
        write_prefer_folder_art(&state, true, |config| {
            assert!(
                config.local.prefer_folder_art,
                "the saved config carries it"
            );
            Ok(())
        })
        .expect("saved");
        assert!(state.config().local.prefer_folder_art);
        assert!(state.sources.local().expect("Local").prefer_folder_art());
        assert!(write_prefer_folder_art(&state, false, |_| Err("disk full".to_owned())).is_err());
        assert!(
            state.config().local.prefer_folder_art,
            "a failed save changes nothing"
        );
    }

    #[test]
    fn the_lookup_settings_are_saved_each_on_its_own_and_a_failed_save_changes_nothing() {
        let state = AppState::default();
        assert!(
            !state.config().local.fetch_artist_pictures,
            "off by default"
        );
        assert!(!state.config().local.fetch_missing_covers, "off by default");
        write_fetch_setting(
            &state,
            |local| &mut local.fetch_artist_pictures,
            true,
            |config| {
                assert!(
                    config.local.fetch_artist_pictures,
                    "the saved config carries it"
                );
                Ok(())
            },
        )
        .expect("saved");
        assert!(state.config().local.fetch_artist_pictures);
        assert!(
            !state.config().local.fetch_missing_covers,
            "the other one stays"
        );
        write_fetch_setting(
            &state,
            |local| &mut local.fetch_missing_covers,
            true,
            |_| Ok(()),
        )
        .expect("saved");
        assert!(state.config().local.fetch_missing_covers);
        assert!(write_fetch_setting(
            &state,
            |local| &mut local.fetch_artist_pictures,
            false,
            |_| Err("disk full".to_owned())
        )
        .is_err());
        assert!(
            state.config().local.fetch_artist_pictures,
            "a failed save changes nothing"
        );
    }

    #[test]
    fn the_analysis_settings_are_saved_and_a_failed_save_changes_nothing() {
        let state = AppState::default();
        assert!(state.config().local.analysis, "on by default");
        write_analysis(
            &state,
            |local| local.analysis = false,
            |config| {
                assert!(!config.local.analysis, "the saved config carries it");
                Ok(())
            },
        )
        .expect("saved");
        assert!(!state.config().local.analysis);
        write_analysis(
            &state,
            |local| local.analysis_pause_while_playing = true,
            |_| Ok(()),
        )
        .expect("saved");
        assert!(state.config().local.analysis_pause_while_playing);
        assert!(!state.config().local.analysis, "one setting at a time");
        // Tracks at once is stored as an offered value.
        write_analysis(&state, |local| local.set_tracks_at_once(3), |_| Ok(())).expect("saved");
        assert_eq!(state.config().local.analysis_tracks_at_once, 2);
        assert!(write_analysis(
            &state,
            |local| local.analysis = true,
            |_| Err("disk full".to_owned())
        )
        .is_err());
        assert!(
            !state.config().local.analysis,
            "a failed save changes nothing"
        );
        // With no analysis attached the status says Local is unavailable.
        assert_eq!(
            crate::analysis::status(&state),
            crate::analysis::unavailable()
        );
    }

    #[test]
    fn a_drive_mark_is_set_and_cleared_once_per_drive_and_needs_a_folder_on_it() {
        use oxitide_local::volume::{LibraryRoot, VolumeId};
        const DRIVE: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000d1}";
        const OTHER: &str = "win-guid:Volume{00000000-0000-0000-0000-0000000000d2}";
        let state = AppState::default();
        let mut config = state.config();
        // Two folders on one drive.
        for path in ["Music", "Jazz"] {
            config.local.roots.push(LibraryRoot {
                volume: VolumeId::from_stored(DRIVE),
                path_in_volume: path.to_owned(),
                label: None,
            });
        }
        state.set_config(config);
        let marks = || state.config().local.read_beside_playback;

        write_read_beside_playback(&state, DRIVE, true, |config| {
            assert_eq!(
                config.local.read_beside_playback,
                [VolumeId::from_stored(DRIVE)],
                "the saved config carries it"
            );
            Ok(())
        })
        .expect("saved");
        // The second folder's switch is the same drive: still one mark.
        write_read_beside_playback(&state, DRIVE, true, |_| Ok(())).expect("saved");
        assert_eq!(marks(), [VolumeId::from_stored(DRIVE)]);

        // No folder on that drive: refused, nothing saved.
        let refused = write_read_beside_playback(&state, OTHER, true, |_| {
            panic!("a refused mark is not saved")
        });
        assert!(refused.unwrap_err().contains("no library folder"));
        assert_eq!(marks(), [VolumeId::from_stored(DRIVE)]);

        // A failed save changes nothing.
        assert!(
            write_read_beside_playback(&state, DRIVE, false, |_| Err("disk full".to_owned()))
                .is_err()
        );
        assert_eq!(marks(), [VolumeId::from_stored(DRIVE)]);

        write_read_beside_playback(&state, DRIVE, false, |_| Ok(())).expect("saved");
        assert!(marks().is_empty());
        // Clearing a mark that is not there, or one on a drive with no folder, is fine.
        write_read_beside_playback(&state, OTHER, false, |_| Ok(())).expect("saved");
        assert!(marks().is_empty());
    }

    #[test]
    fn finishing_onboarding_marks_the_config_once_and_only_after_a_save() {
        let state = AppState::default();
        assert!(!state.config().ui.onboarded);
        assert_eq!(
            mark_onboarded(&state, |_| Err("disk full".to_owned())).unwrap_err(),
            "disk full"
        );
        assert!(
            !state.config().ui.onboarded,
            "a failed save leaves the marker unset"
        );

        let saves = std::cell::Cell::new(0_u32);
        mark_onboarded(&state, |config| {
            assert!(config.ui.onboarded, "the saved config carries the marker");
            saves.set(saves.get() + 1);
            Ok(())
        })
        .unwrap();
        mark_onboarded(&state, |_| {
            saves.set(saves.get() + 1);
            Ok(())
        })
        .unwrap();
        assert_eq!(saves.get(), 1, "a second call finds the marker set");
        assert!(state.config().ui.onboarded);
        assert_eq!(state.app_gate(), AppGate::App);
    }

    #[test]
    fn sync_command_parsing_skips_async_and_attributes() {
        let source = "#[tauri::command]\npub fn a(x: u8) {}\n#[tauri::command(async)]\npub fn b() {}\n#[tauri::command]\npub async fn c() {}\n#[tauri::command]\n#[allow(dead_code)]\npub fn d<T>() {}\n";
        assert_eq!(sync_commands(source), vec!["a", "d"]);
    }

    #[test]
    fn a_sign_out_parks_only_when_tidal_is_the_only_enabled_source() {
        use crate::session::{load, save, Session, SessionItem};

        let dir = std::env::temp_dir().join(format!("oxitide-signout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("session.json");
        let parked = dir.join("session.parked.json");
        let item = |track_id: TrackRef| SessionItem {
            track_id,
            title: "T".into(),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 3,
            cover: None,
            explicit: None,
            ai: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        };
        let mixed = Session {
            queue: vec![
                item(TrackRef::tidal(1)),
                item(TrackRef::parse("local:f3k9a").unwrap()),
            ],
            current_index: Some(1),
            ..Session::default()
        };

        // Local is enabled too: nothing is parked, and the mixed queue stays put.
        save(&live, &mixed).unwrap();
        assert!(!sign_out_queue(false, None, Some(&parked), Some(7)));
        assert_eq!(load(&live).map(|session| session.queue.len()), Some(2));
        assert!(!parked.exists());

        // TIDAL is the only enabled source: the queue is parked for the account.
        let saver = crate::session::SessionSaver::start(live.clone(), Duration::from_secs(60));
        assert!(sign_out_queue(true, Some(&saver), Some(&parked), Some(7)));
        assert!(!live.exists());
        let kept = load(&parked).expect("the queue is parked");
        assert_eq!((kept.owner, kept.queue.len()), (Some(7), 2));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn replay_wav_has_a_canonical_pcm16_header() {
        let wav = wav_pcm16(&[0.0, 1.0, -1.0, 0.5], 2, 48_000);
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 36 + 8);
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes([wav[22], wav[23]]), 2, "channels");
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
        assert_eq!(&wav[36..40], b"data");
        let data: Vec<i16> = wav[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(data, vec![0, i16::MAX, -i16::MAX, 16_384]);
    }

    #[test]
    fn queue_item_from_track_carries_name_link_ids() {
        let track: Track = serde_json::from_value(serde_json::json!({
            "id": 5,
            "title": "Song",
            "duration": 200,
            "artists": [{ "id": 1, "name": "Crosby, Stills" }, { "id": 2, "name": "Nash" }],
            "album": { "id": 9, "title": "LP", "cover": "c" }
        }))
        .unwrap();
        let item = queue_item_from_track(&track);
        assert_eq!(item.artist, "Crosby, Stills, Nash");
        assert_eq!(
            item.artist_refs,
            vec![
                ArtistLink {
                    artist: ArtistRef::tidal(1),
                    name: "Crosby, Stills".into()
                },
                ArtistLink {
                    artist: ArtistRef::tidal(2),
                    name: "Nash".into()
                },
            ]
        );
        assert_eq!(item.album_id, Some(AlbumRef::tidal(9)));
    }

    #[test]
    fn queue_item_ids_are_optional_on_the_wire() {
        let item: QueueItem =
            serde_json::from_value(serde_json::json!({ "track_id": 1, "title": "T" })).unwrap();
        assert!(item.artist_refs.is_empty());
        assert_eq!(item.album_id, None);
        let value = serde_json::to_value(&item).unwrap();
        assert!(value.get("artist_refs").is_none() && value.get("album_id").is_none());
    }

    fn outcome(state: Option<&str>) -> auth::RedirectOutcome {
        auth::RedirectOutcome {
            code: "c".into(),
            state: state.map(str::to_string),
        }
    }

    fn pending(redirect_uri: &str, state: &str) -> PendingLogin {
        PendingLogin {
            pkce: Pkce::from_parts("v".into(), "k".into()),
            state: state.into(),
            redirect_uri: redirect_uri.into(),
        }
    }

    #[test]
    fn verify_login_state_accepts_a_match() {
        assert!(verify_login_state("s", &outcome(Some("s")), true).is_ok());
        assert!(verify_login_state("s", &outcome(Some("s")), false).is_ok());
    }

    #[test]
    fn verify_login_state_rejects_mismatch() {
        assert!(verify_login_state("s", &outcome(Some("other")), true).is_err());
        assert!(verify_login_state("s", &outcome(Some("other")), false).is_err());
    }

    #[test]
    fn verify_login_state_requires_presence_only_when_asked() {
        assert!(verify_login_state("s", &outcome(None), true).is_err());
        assert!(verify_login_state("s", &outcome(None), false).is_ok());
    }

    #[test]
    fn paste_redirect_is_accepted_by_the_shared_completion() {
        let login = pending(PKCE_REDIRECT_PASTE, "s");
        let out = parse_and_check(
            &login,
            "https://tidal.com/android/login/auth?code=XYZ&state=s",
        )
        .unwrap();
        assert_eq!(out.code, "XYZ");
    }

    #[test]
    fn deep_link_redirect_requires_the_tidal_scheme() {
        let login = pending(PKCE_REDIRECT_DEEP_LINK, "s");
        assert!(parse_and_check(
            &login,
            "https://tidal.com/android/login/auth?code=XYZ&state=s"
        )
        .is_err());
        let out = parse_and_check(&login, "tidal://login/auth?code=XYZ&state=s").unwrap();
        assert_eq!(out.code, "XYZ");
    }

    #[test]
    fn missing_state_is_required_for_deep_links_but_not_for_paste() {
        assert!(parse_and_check(
            &pending(PKCE_REDIRECT_DEEP_LINK, "s"),
            "tidal://login/auth?code=XYZ"
        )
        .is_err());
        assert!(parse_and_check(
            &pending(PKCE_REDIRECT_PASTE, "s"),
            "https://tidal.com/android/login/auth?code=XYZ"
        )
        .is_ok());
    }

    #[test]
    fn a_rejected_redirect_does_not_clear_the_pending_login() {
        let state = AppState::default();
        state.set_pending(pending(PKCE_REDIRECT_DEEP_LINK, "s"));
        assert!(take_and_validate(&state, "https://evil.example/cb?code=x").is_err());
        assert!(
            state.take_pending().is_some(),
            "pending login must survive a rejected redirect"
        );
    }

    #[test]
    fn a_valid_redirect_consumes_the_pending_login() {
        let state = AppState::default();
        state.set_pending(pending(PKCE_REDIRECT_DEEP_LINK, "s"));
        assert!(take_and_validate(&state, "tidal://login/auth?code=x&state=s").is_ok());
        assert!(state.take_pending().is_none());
    }

    fn sample_tokens(access: &str, refresh: Option<&str>) -> TokenSet {
        TokenSet {
            access_token: access.into(),
            refresh_token: refresh.map(|r| r.into()),
            token_type: "Bearer".into(),
            expires_at: None,
        }
    }

    #[test]
    fn login_prompt_serializes_url() {
        let dto = LoginPrompt {
            url: "https://example.test/login".to_string(),
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["url"], "https://example.test/login");
    }

    #[test]
    fn cache_status_dto_serializes_pending_bytes() {
        let dto = CacheStatusDto {
            dir: "C:\\cache".into(),
            used_bytes: 10,
            pending_bytes: 5,
            max_bytes: 100,
            usable: true,
            configured_dir: String::new(),
            restart_pending: true,
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["used_bytes"], 10);
        assert_eq!(value["pending_bytes"], 5);
        assert_eq!(value["restart_pending"], true);
    }

    #[test]
    fn cache_dir_input_is_trimmed_and_unquoted() {
        assert_eq!(clean_cache_dir("  D:\\Cache  "), "D:\\Cache");
        assert_eq!(
            clean_cache_dir("\"D:\\My Music\\Cache\""),
            "D:\\My Music\\Cache"
        );
        assert_eq!(clean_cache_dir(" \" D:\\Cache \" "), "D:\\Cache");
        assert_eq!(clean_cache_dir("\""), "\"");
        assert_eq!(clean_cache_dir(""), "");
    }

    #[test]
    fn cache_dir_check_wants_an_absolute_writable_folder() {
        assert_eq!(check_cache_dir(""), Ok(()));
        assert_eq!(check_cache_dir("cache"), Err("relative".into()));
        let dir = std::env::temp_dir().join(format!("oxitide-cache-dir-{}", std::process::id()));
        let nested = dir.join("a").join("b");
        assert_eq!(check_cache_dir(&nested.display().to_string()), Ok(()));
        assert!(nested.is_dir(), "the check creates the folder");
        // A file where the folder should be.
        let file = dir.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(
            check_cache_dir(&file.join("cache").display().to_string()),
            Err("unusable".into())
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_problem_serializes_for_the_ui() {
        let problem = crate::config::ConfigProblem {
            message: "invalid escape sequence".into(),
            line: Some(3),
            backup: Some("C:\\x\\config.toml.bak".into()),
        };
        let value = serde_json::to_value(&problem).unwrap();
        assert_eq!(value["message"], "invalid escape sequence");
        assert_eq!(value["line"], 3);
        assert_eq!(value["backup"], "C:\\x\\config.toml.bak");
    }

    #[test]
    fn track_page_dto_serializes_fields() {
        let dto = TrackPageDto {
            items: Vec::new(),
            total: 7,
            offset: 100,
            limit: 50,
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["total"], 7);
        assert_eq!(value["offset"], 100);
        assert_eq!(value["limit"], 50);
        assert!(value["items"].is_array());
    }

    #[test]
    fn history_page_dto_serializes_fields() {
        let dto = HistoryPageDto {
            items: Vec::new(),
            total: 3,
            offset: 1,
            limit: 100,
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["total"], 3);
        assert_eq!(value["offset"], 1);
        assert_eq!(value["limit"], 100);
        assert!(value["items"].as_array().unwrap().is_empty());
    }

    #[test]
    fn session_info_dto_serializes_fields() {
        let dto = SessionInfoDto {
            country_code: "GR".to_string(),
            user_id: 42,
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["country_code"], "GR");
        assert_eq!(value["user_id"], 42);
    }

    fn online(restored: Restored) -> (SessionInfo, TokenSet) {
        match restored {
            Restored::Online(session, tokens) => (session, tokens),
            other => panic!("expected an online restore, got {other:?}"),
        }
    }

    fn saved_session() -> SessionInfo {
        SessionInfo {
            session_id: "saved".into(),
            country_code: "GR".into(),
            user_id: 42,
        }
    }

    /// A base URL nothing listens on: every request fails to connect.
    fn unreachable_base() -> String {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        format!("http://127.0.0.1:{port}/")
    }

    #[tokio::test]
    async fn an_unreachable_tidal_restores_the_saved_session_offline() {
        let store = MemoryStore::default();
        store.save(&sample_tokens("good", Some("rt"))).unwrap();
        let base = unreachable_base();
        let restored = restore_tokens(
            &reqwest::Client::new(),
            &base,
            &format!("{base}token"),
            &store,
            Some(saved_session()),
        )
        .await
        .unwrap();
        match restored {
            Some(Restored::Offline(session, tokens)) => {
                assert_eq!(session.user_id, 42);
                assert_eq!(tokens.access_token, "good");
            }
            other => panic!("expected an offline restore, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_unreachable_tidal_without_a_saved_session_restores_nothing() {
        let store = MemoryStore::default();
        store.save(&sample_tokens("good", Some("rt"))).unwrap();
        let base = unreachable_base();
        let restored = restore_tokens(
            &reqwest::Client::new(),
            &base,
            &format!("{base}token"),
            &store,
            None,
        )
        .await
        .unwrap();
        assert!(restored.is_none());
    }

    #[tokio::test]
    async fn a_revoked_login_never_starts_offline() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/sessions"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(400).set_body_string("invalid_grant"))
            .mount(&server)
            .await;
        let store = MemoryStore::default();
        store
            .save(&sample_tokens("stale", Some("revoked")))
            .unwrap();
        let base = format!("{}/", server.uri());
        let restored = restore_tokens(
            &reqwest::Client::new(),
            &base,
            &format!("{}/token", server.uri()),
            &store,
            Some(saved_session()),
        )
        .await
        .unwrap();
        assert!(restored.is_none(), "a revoked login must lead to sign-in");
    }

    #[test]
    fn the_saved_session_round_trips() {
        let dir =
            std::env::temp_dir().join(format!("oxitide-saved-session-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tidal_session.json");
        save_session(Some(&path), &saved_session());
        assert_eq!(load_saved_session(Some(&path)), Some(saved_session()));
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(load_saved_session(Some(&path)), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn restore_tokens_returns_none_without_stored_token() {
        let server = MockServer::start().await;
        let store = MemoryStore::default();
        let http = reqwest::Client::new();
        let base = format!("{}/", server.uri());
        let restored = restore_tokens(
            &http,
            &base,
            &format!("{}/token", server.uri()),
            &store,
            None,
        )
        .await
        .unwrap();
        assert!(restored.is_none());
    }

    #[tokio::test]
    async fn restore_tokens_uses_valid_stored_token() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/sessions"))
            .and(header("authorization", "Bearer good"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "sessionId": "s", "countryCode": "GR", "userId": 7
            })))
            .mount(&server)
            .await;
        let store = MemoryStore::default();
        store.save(&sample_tokens("good", Some("rt"))).unwrap();
        let http = reqwest::Client::new();
        let base = format!("{}/", server.uri());
        let restored = restore_tokens(
            &http,
            &base,
            &format!("{}/token", server.uri()),
            &store,
            None,
        )
        .await
        .unwrap()
        .map(online)
        .unwrap();
        assert_eq!(restored.0.user_id, 7);
        assert_eq!(restored.1.access_token, "good");
    }

    #[tokio::test]
    async fn restore_tokens_refreshes_on_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/sessions"))
            .and(header("authorization", "Bearer stale"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/sessions"))
            .and(header("authorization", "Bearer fresh"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "sessionId": "s", "countryCode": "GR", "userId": 9
            })))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "fresh", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server)
            .await;
        let store = MemoryStore::default();
        store.save(&sample_tokens("stale", Some("old-rt"))).unwrap();
        let http = reqwest::Client::new();
        let base = format!("{}/", server.uri());
        let restored = restore_tokens(
            &http,
            &base,
            &format!("{}/token", server.uri()),
            &store,
            None,
        )
        .await
        .unwrap()
        .map(online)
        .unwrap();
        assert_eq!(restored.0.user_id, 9);
        assert_eq!(restored.1.access_token, "fresh");
        // Refresh response omitted refresh_token: the previous one is preserved
        // and persisted.
        assert_eq!(restored.1.refresh_token.as_deref(), Some("old-rt"));
        assert_eq!(store.load().unwrap().unwrap().access_token, "fresh");
    }

    #[tokio::test]
    async fn restore_tokens_returns_none_when_refresh_fails() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/sessions"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let store = MemoryStore::default();
        store.save(&sample_tokens("stale", Some("bad-rt"))).unwrap();
        let http = reqwest::Client::new();
        let base = format!("{}/", server.uri());
        let restored = restore_tokens(
            &http,
            &base,
            &format!("{}/token", server.uri()),
            &store,
            None,
        )
        .await
        .unwrap();
        assert!(restored.is_none());
    }

    #[test]
    fn favorite_ids_dto_serializes_arrays() {
        let dto = oxitide_tidal::library::FavoriteIds {
            tracks: vec![1, 2],
            albums: vec![3],
            artists: vec![],
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["tracks"], serde_json::json!([1, 2]));
        assert_eq!(value["albums"], serde_json::json!([3]));
        assert_eq!(value["artists"], serde_json::json!([]));
    }

    #[test]
    fn playlist_dto_uses_camel_case_for_track_count() {
        let dto = oxitide_tidal::models::Playlist {
            uuid: "u".into(),
            title: "T".into(),
            description: None,
            number_of_tracks: 3,
            duration: 0,
            image: None,
            square_image: Some("sq".into()),
            created: Some("2026-01-05T00:00:00.000+0000".into()),
            last_item_added_at: None,
            last_updated: None,
            public_playlist: Some(true),
            number_of_followers: Some(4),
            creator: None,
            owned: true,
        };
        let value = serde_json::to_value(&dto).unwrap();
        assert_eq!(value["numberOfTracks"], serde_json::json!(3));
        assert_eq!(value["uuid"], serde_json::json!("u"));
        assert_eq!(value["squareImage"], serde_json::json!("sq"));
        assert_eq!(value["publicPlaylist"], serde_json::json!(true));
        assert_eq!(value["numberOfFollowers"], serde_json::json!(4));
        assert_eq!(
            value["created"],
            serde_json::json!("2026-01-05T00:00:00.000+0000")
        );
        assert_eq!(value["lastItemAddedAt"], serde_json::Value::Null);
        assert_eq!(value["lastUpdated"], serde_json::Value::Null);
    }

    #[test]
    fn perf_queue_build_requires_a_session() {
        let items = vec![QueueItem {
            track_id: TrackRef::tidal(1),
            title: "T".into(),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 1,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }];
        let result = perf_queue_build_items(items, 0);
        assert!(
            result.is_err(),
            "the perf command must not run outside a session"
        );
        assert_eq!(result.unwrap_err(), "no perf session");
    }

    fn tidal_client(server: &MockServer) -> TidalClient {
        TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            SessionInfo {
                session_id: "s".into(),
                country_code: "GR".into(),
                user_id: 1,
            },
            TokenSet {
                access_token: "AT".into(),
                refresh_token: Some("RT".into()),
                token_type: "Bearer".into(),
                expires_at: None,
            },
            Arc::new(MemoryStore::default()),
        )
    }

    #[test]
    fn track_flag_dto_serializes_camel_case_free_fields() {
        let dto = TrackFlagDto {
            track_id: 7,
            explicit: Some(true),
            ai: None,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"track_id": 7, "explicit": true, "ai": null})
        );
    }

    #[tokio::test]
    async fn queue_items_from_ids_preserves_order_and_maps_track_fields() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 1, "title": "One", "duration": 210,
                "artists": [{"id": 5, "name": "A"}, {"id": 6, "name": "B"}],
                "album": {"id": 9, "title": "Album", "cover": "660f113b-e63f-4c2b-a021-33350ca6948b"}
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 2, "title": "Two", "duration": 90, "artists": []
            })))
            .mount(&server)
            .await;

        let items = queue_items_from_ids(&tidal_client(&server), &[2, 1], None)
            .await
            .unwrap();

        assert_eq!(items.len(), 2);
        assert_eq!(items[0].track_id, TrackRef::tidal(2));
        assert_eq!(items[0].album, "");
        assert_eq!(items[1].track_id, TrackRef::tidal(1));
        assert_eq!(items[1].title, "One");
        assert_eq!(items[1].artist, "A, B");
        assert_eq!(items[1].album, "Album");
        assert_eq!(items[1].duration_secs, 210);
        assert_eq!(
            items[1].cover.as_ref().map(|c| c.as_str()),
            Some("tidal:660f113b-e63f-4c2b-a021-33350ca6948b")
        );
    }

    #[tokio::test]
    async fn queue_items_from_ids_fails_fast_on_a_mid_list_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 1, "title": "One"
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let err = queue_items_from_ids(&tidal_client(&server), &[1, 2], None)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Api { status: 500, .. }), "got {err:?}");
    }

    fn content(block_explicit: bool, block_ai: bool) -> crate::config::ContentConfig {
        crate::config::ContentConfig {
            block_explicit,
            block_ai,
            ..Default::default()
        }
    }

    fn v1_track(id: u64, explicit: bool) -> serde_json::Value {
        serde_json::json!({
            "id": id, "title": format!("T{id}"), "duration": 100,
            "artists": [{"id": 1, "name": "A"}], "explicit": explicit
        })
    }

    #[tokio::test]
    async fn resolve_playable_items_filters_explicit_without_enrichment() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(1, true)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(2, false)))
            .mount(&server)
            .await;

        let store = crate::track_flags::TrackFlagsStore::start(None);
        let client = tidal_client(&server);
        let (items, kept) =
            resolve_playable_items(&client, &[1, 2], Some(&store), &content(true, false))
                .await
                .unwrap();

        assert_eq!(kept, vec![2]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].track_id, TrackRef::tidal(2));
        assert_eq!(
            store.get(&TrackRef::tidal(2)).unwrap().explicit,
            Some(false)
        );
    }

    fn local_item(id: &str) -> QueueItem {
        QueueItem {
            track_id: TrackRef::new("local", id).unwrap(),
            title: id.to_string(),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 100,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    /// V2-D13: the commands that take queue items judge a `local:` track by the
    /// flag its row noted, with no fetch and no query; TIDAL's refs pass as before.
    #[test]
    fn queue_items_hide_an_explicit_local_track_only_while_block_explicit_is_on() {
        let state = AppState::default();
        let store = std::sync::Arc::new(crate::track_flags::TrackFlagsStore::start(None));
        let (loud, mild) = (local_item("loud"), local_item("mild"));
        store.record_local_explicit([(&loud.track_id, Some(true)), (&mild.track_id, Some(false))]);
        state.set_track_flags(store);
        let items = || vec![loud.clone(), mild.clone()];

        let (kept, start) = unblocked_items(&state, items(), 1).unwrap();
        assert_eq!((kept.len(), start), (2, 1), "filters off: all stay");

        let mut config = state.config();
        config.content.block_explicit = true;
        state.set_config(config);
        let (kept, start) = unblocked_items(&state, items(), 1).unwrap();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].track_id, mild.track_id);
        assert_eq!(start, 0, "the start follows its track");
        let (kept, start) = unblocked_items(&state, items(), 0).unwrap();
        assert_eq!(
            (kept[0].track_id.clone(), start),
            (mild.track_id.clone(), 0)
        );

        let error = unblocked_items(&state, vec![loud.clone()], 0).unwrap_err();
        assert!(error.contains("hidden by your content filters"), "{error}");
        assert!(unblocked_items(&state, Vec::new(), 0).unwrap().0.is_empty());
    }

    #[tokio::test]
    async fn resolve_playable_items_does_not_enrich_when_filters_are_off() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(1, false)))
            .mount(&server)
            .await;
        let store = crate::track_flags::TrackFlagsStore::start(None);
        let client = tidal_client(&server);
        let (items, kept) =
            resolve_playable_items(&client, &[1], Some(&store), &content(false, false))
                .await
                .unwrap();
        assert_eq!(kept, vec![1]);
        assert_eq!(items.len(), 1);
    }

    #[tokio::test]
    async fn resolve_playable_items_filters_ai_after_enrichment() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(1, false)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(2, false)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [
                    {"id": "1", "type": "tracks", "attributes": {"explicit": false, "ai": true}},
                    {"id": "2", "type": "tracks", "attributes": {"explicit": false, "ai": false}}
                ]
            })))
            .mount(&server)
            .await;

        let store = crate::track_flags::TrackFlagsStore::start(None);
        let client = tidal_client(&server);
        let (items, kept) =
            resolve_playable_items(&client, &[1, 2], Some(&store), &content(false, true))
                .await
                .unwrap();

        assert_eq!(kept, vec![2]);
        assert_eq!(items[0].track_id, TrackRef::tidal(2));
    }

    #[tokio::test]
    async fn resolve_playable_items_fails_open_when_enrichment_fails() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v1_track(1, false)))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let store = crate::track_flags::TrackFlagsStore::start(None);
        let client = tidal_client(&server);
        let (items, kept) =
            resolve_playable_items(&client, &[1], Some(&store), &content(false, true))
                .await
                .unwrap();

        assert_eq!(kept, vec![1], "unknown ai must not block");
        assert_eq!(items.len(), 1);
    }

    fn page_track(id: u64, complete: bool) -> PageTrackDto {
        if complete {
            PageTrackDto {
                id,
                title: Some(format!("T{id}")),
                artists: Some(vec!["A".into()]),
                album: Some("B".into()),
                duration: Some(200),
                cover: Some("660f113b-e63f-4c2b-a021-33350ca6948b".into()),
                explicit: Some(false),
            }
        } else {
            PageTrackDto {
                id,
                title: None,
                artists: None,
                album: None,
                duration: None,
                cover: None,
                explicit: None,
            }
        }
    }

    fn queue_row(id: u64) -> QueueItem {
        QueueItem {
            track_id: TrackRef::tidal(id),
            title: format!("T{id}"),
            artist: "A".into(),
            album: "B".into(),
            duration_secs: 200,
            cover: None,
            artist_refs: Vec::new(),
            album_id: None,
            autoplay: false,
            ordinal: None,
        }
    }

    #[tokio::test]
    async fn queue_items_from_page_items_skips_fetch_for_complete_metadata() {
        let server = MockServer::start().await;
        // No /tracks/{id} mock is mounted; any fetch would 404 and fail the call.
        let items =
            queue_items_from_page_items(&tidal_client(&server), &[page_track(1, true)], None)
                .await
                .unwrap();
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        assert_eq!(items[0].title, "T1");
        assert_eq!(items[0].artist, "A");
        assert_eq!(items[0].album, "B");
        assert_eq!(items[0].duration_secs, 200);
        assert_eq!(
            items[0].cover.as_ref().map(|c| c.as_str()),
            Some("tidal:660f113b-e63f-4c2b-a021-33350ca6948b")
        );
    }

    #[tokio::test]
    async fn queue_items_from_page_items_fetches_only_incomplete_metadata() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 2, "title": "Fetched", "duration": 180,
                "artists": [{"id": 5, "name": "Artist"}],
                "album": {"id": 7, "title": "Album", "cover": "cover-2"}
            })))
            .mount(&server)
            .await;
        let items = queue_items_from_page_items(
            &tidal_client(&server),
            &[page_track(1, true), page_track(2, false)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].track_id, TrackRef::tidal(1));
        assert_eq!(items[1].track_id, TrackRef::tidal(2));
        assert_eq!(items[1].title, "Fetched");
        assert_eq!(items[1].duration_secs, 180);
    }

    #[tokio::test]
    async fn queue_items_from_page_items_resolves_duplicate_incomplete_ids_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "id": 2, "title": "Fetched", "duration": 180,
                "artists": [{"id": 5, "name": "Artist"}]
            })))
            .mount(&server)
            .await;
        let items = queue_items_from_page_items(
            &tidal_client(&server),
            &[page_track(2, false), page_track(2, false)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].track_id, TrackRef::tidal(2));
        assert_eq!(items[1].track_id, TrackRef::tidal(2));
        assert_eq!(items[0].title, "Fetched");
        assert_eq!(items[1].title, "Fetched");
        let requests = server.received_requests().await.unwrap();
        let track_gets = requests
            .iter()
            .filter(|request| request.url.path() == "/tracks/2")
            .count();
        assert_eq!(track_gets, 1, "duplicate incomplete ids must cost one GET");
    }

    #[tokio::test]
    async fn queue_items_from_page_items_records_embedded_explicit() {
        let server = MockServer::start().await;
        let store = crate::track_flags::TrackFlagsStore::start(None);
        let mut track = page_track(1, true);
        track.explicit = Some(true);
        queue_items_from_page_items(&tidal_client(&server), &[track], Some(&store))
            .await
            .unwrap();
        let known = store.known(&[TrackRef::tidal(1)]);
        assert_eq!(known[0].1.explicit, Some(true));
    }

    #[tokio::test]
    async fn filter_playable_items_blocks_and_reports_kept_ids() {
        let server = MockServer::start().await;
        let store = crate::track_flags::TrackFlagsStore::start(None);
        store.record_explicit(TrackRef::tidal(2), true);
        let (kept, ids) = filter_playable_items(
            &tidal_client(&server),
            &[1, 2],
            vec![queue_row(1), queue_row(2)],
            Some(&store),
            &content(true, false),
        )
        .await
        .unwrap();
        assert_eq!(ids, vec![1]);
        assert_eq!(kept.len(), 1);
    }

    #[tokio::test]
    async fn filter_playable_items_enriches_ai_flags() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "data": [
                    {"id": "1", "type": "tracks", "attributes": {"explicit": false, "ai": true}},
                    {"id": "2", "type": "tracks", "attributes": {"explicit": false, "ai": false}}
                ]
            })))
            .mount(&server)
            .await;
        let store = crate::track_flags::TrackFlagsStore::start(None);
        let (kept, ids) = filter_playable_items(
            &tidal_client(&server),
            &[1, 2],
            vec![queue_row(1), queue_row(2)],
            Some(&store),
            &content(false, true),
        )
        .await
        .unwrap();
        assert_eq!(ids, vec![2]);
        assert_eq!(kept[0].track_id, TrackRef::tidal(2));
    }

    #[test]
    fn external_url_accepts_http_and_https() {
        assert_eq!(
            external_url("https://twitter.com/acdc").unwrap().as_str(),
            "https://twitter.com/acdc"
        );
        assert!(external_url("http://example.com/").is_ok());
    }

    #[test]
    fn external_url_rejects_unsafe_schemes_and_missing_hosts() {
        for raw in [
            "javascript:alert(1)",
            "file:///C:/secret",
            "data:text/html,x",
            "https://",
            "",
        ] {
            assert!(external_url(raw).is_err(), "{raw} should be rejected");
        }
    }

    struct FakeSearch {
        hits: SearchHits,
        fail: bool,
        limits: Mutex<Vec<u32>>,
        wait_for: Option<Arc<Notify>>,
        release: Option<Arc<Notify>>,
    }

    impl FakeSearch {
        fn new(hits: SearchHits) -> Self {
            Self {
                hits,
                fail: false,
                limits: Mutex::new(Vec::new()),
                wait_for: None,
                release: None,
            }
        }
    }

    /// A source's generic library for the library read tests: it records each
    /// read as the source received it, and fails every read when `fail` is set.
    #[derive(Default)]
    struct FakeLibrary {
        calls: Mutex<Vec<String>>,
        fail: Option<SourceError>,
    }

    struct FakeSource {
        key: SourceKey,
        known: Vec<TrackRef>,
        summary_calls: Mutex<Vec<Vec<TrackRef>>>,
        summary_error: Option<SourceError>,
        search: Option<FakeSearch>,
        favorites: bool,
        favorite_set: FavoriteRefs,
        favorite_calls: Mutex<Vec<(String, bool)>>,
        favorite_error: Option<SourceError>,
        library: Option<FakeLibrary>,
        state: SourceState,
    }

    impl FakeSource {
        fn new(key: &str) -> Self {
            Self {
                key: SourceKey::new(key).unwrap(),
                known: Vec::new(),
                summary_calls: Mutex::new(Vec::new()),
                summary_error: None,
                search: None,
                favorites: false,
                favorite_set: FavoriteRefs {
                    tracks: Vec::new(),
                    albums: Vec::new(),
                    artists: Vec::new(),
                },
                favorite_calls: Mutex::new(Vec::new()),
                favorite_error: None,
                library: None,
                state: SourceState::Ready,
            }
        }

        fn knows(mut self, tracks: &[&str]) -> Self {
            self.known = tracks
                .iter()
                .map(|track| TrackRef::parse(track).unwrap())
                .collect();
            self
        }

        fn with_search(mut self, hits: SearchHits) -> Self {
            self.search = Some(FakeSearch::new(hits));
            self
        }

        fn failing(mut self) -> Self {
            if let Some(search) = &mut self.search {
                search.fail = true;
            }
            self
        }

        fn with_favorites(mut self) -> Self {
            self.favorites = true;
            self
        }

        fn with_favorite_set(mut self, favorites: FavoriteRefs) -> Self {
            self.favorites = true;
            self.favorite_set = favorites;
            self
        }

        fn with_library(mut self) -> Self {
            self.library = Some(FakeLibrary::default());
            self
        }

        fn failing_library(mut self, error: SourceError) -> Self {
            self.library = Some(FakeLibrary {
                calls: Mutex::new(Vec::new()),
                fail: Some(error),
            });
            self
        }

        /// Records one library read, or fails it when the fake is set to.
        fn library_read(&self, call: String) -> Result<(), SourceError> {
            let Some(library) = &self.library else {
                return Err(SourceError::Unsupported("the fake has no library".into()));
            };
            library.calls.lock().unwrap().push(call);
            match &library.fail {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }

        fn library_calls(&self) -> Vec<String> {
            self.library
                .as_ref()
                .map(|library| library.calls.lock().unwrap().clone())
                .unwrap_or_default()
        }
    }

    impl Playback for FakeSource {
        fn resolve(&self, _track: &TrackRef, _quality: Quality) -> Result<Resolved, SourceError> {
            Err(SourceError::Unsupported("the fake cannot play".into()))
        }
    }

    #[async_trait]
    impl Metadata for FakeSource {
        async fn track_summaries(
            &self,
            tracks: &[TrackRef],
        ) -> Result<Vec<Option<TrackSummary>>, SourceError> {
            self.summary_calls.lock().unwrap().push(tracks.to_vec());
            if let Some(error) = &self.summary_error {
                return Err(error.clone());
            }
            Ok(tracks
                .iter()
                .map(|track| {
                    self.known.contains(track).then(|| {
                        TrackSummary::new(
                            track.clone(),
                            format!("{} {}", self.key, track.id()),
                            "Fake artist",
                            1,
                        )
                    })
                })
                .collect())
        }
    }

    #[async_trait]
    impl Search for FakeSource {
        async fn search(&self, _query: &str, limit: u32) -> Result<SearchHits, SourceError> {
            let Some(search) = &self.search else {
                return Err(SourceError::Unsupported("the fake has no search".into()));
            };
            search.limits.lock().unwrap().push(limit);
            if let Some(wait) = &search.wait_for {
                wait.notified().await;
            }
            if let Some(release) = &search.release {
                release.notify_one();
            }
            if search.fail {
                return Err(SourceError::Network("the fake search failed".into()));
            }
            Ok(search.hits.clone())
        }
    }

    #[async_trait]
    impl Favorites for FakeSource {
        async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError> {
            match &self.favorite_error {
                Some(error) => Err(error.clone()),
                None => Ok(self.favorite_set.clone()),
            }
        }

        async fn set_track(&self, track: &TrackRef, favorite: bool) -> Result<(), SourceError> {
            self.favorite_calls
                .lock()
                .unwrap()
                .push((format!("track:{}", track.as_str()), favorite));
            match &self.favorite_error {
                Some(error) => Err(error.clone()),
                None => Ok(()),
            }
        }

        async fn set_album(&self, album: &AlbumRef, favorite: bool) -> Result<(), SourceError> {
            self.favorite_calls
                .lock()
                .unwrap()
                .push((format!("album:{}", album.as_str()), favorite));
            Ok(())
        }

        async fn set_artist(&self, artist: &ArtistRef, favorite: bool) -> Result<(), SourceError> {
            self.favorite_calls
                .lock()
                .unwrap()
                .push((format!("artist:{}", artist.as_str()), favorite));
            Ok(())
        }
    }

    #[async_trait]
    impl Library for FakeSource {
        async fn albums(&self, query: &AlbumQuery) -> Result<Paged<AlbumSummary>, SourceError> {
            self.library_read(format!(
                "albums {:?} {} {}",
                query.genres, query.page.offset, query.page.limit
            ))?;
            let album = AlbumRef::new(self.key.as_str(), "1").unwrap();
            Ok(Paged {
                items: vec![AlbumSummary::new(album, "Album", "Artist")],
                total: 1,
            })
        }

        async fn artists(&self, query: &ArtistQuery) -> Result<Paged<ArtistSummary>, SourceError> {
            self.library_read(format!(
                "artists {} {} {}",
                query.include_track_artists, query.page.offset, query.page.limit
            ))?;
            Ok(Paged {
                items: Vec::new(),
                total: 0,
            })
        }

        async fn tracks(&self, query: &TrackQuery) -> Result<Paged<TrackSummary>, SourceError> {
            self.library_read(format!(
                "tracks {:?} {:?} {:?} {} {}",
                query.filter,
                query.artist.as_ref().map(|artist| artist.as_str()),
                query.album.as_ref().map(|album| album.as_str()),
                query.page.offset,
                query.page.limit
            ))?;
            Ok(Paged {
                items: Vec::new(),
                total: 0,
            })
        }

        async fn album(&self, album: &AlbumRef) -> Result<AlbumDetail, SourceError> {
            self.library_read(format!("album {}", album.as_str()))?;
            Ok(AlbumDetail {
                album: AlbumSummary::new(album.clone(), "Album", "Artist"),
                tracks: Vec::new(),
            })
        }

        async fn artist(&self, artist: &ArtistRef) -> Result<ArtistDetail, SourceError> {
            self.library_read(format!("artist {}", artist.as_str()))?;
            Ok(ArtistDetail {
                artist: ArtistSummary::new(artist.clone(), "Artist"),
                albums: Vec::new(),
            })
        }

        async fn genres(&self, _within: &[String]) -> Result<Vec<GenreHit>, SourceError> {
            self.library_read("genres".to_string())?;
            Ok(vec![GenreHit {
                name: "Jazz".to_string(),
                tracks: 1,
                albums: 1,
                artists: Some(1),
            }])
        }

        async fn folder(
            &self,
            id: Option<&str>,
            page: Page,
        ) -> Result<Paged<FolderEntry>, SourceError> {
            self.library_read(format!("folder {id:?} {} {}", page.offset, page.limit))?;
            Ok(Paged {
                items: Vec::new(),
                total: 0,
            })
        }
    }

    impl Source for FakeSource {
        fn key(&self) -> &SourceKey {
            &self.key
        }

        fn kind(&self) -> SourceKind {
            SourceKind::Local
        }

        fn name(&self) -> String {
            self.key.as_str().to_uppercase()
        }

        fn status(&self) -> SourceStatus {
            SourceStatus {
                state: self.state,
                message: None,
            }
        }

        fn playback(&self) -> &dyn Playback {
            self
        }

        fn metadata(&self) -> &dyn Metadata {
            self
        }

        fn as_search(&self) -> Option<&dyn Search> {
            if self.search.is_some() {
                Some(self)
            } else {
                None
            }
        }

        fn as_library(&self) -> Option<&dyn Library> {
            if self.library.is_some() {
                Some(self)
            } else {
                None
            }
        }

        fn as_favorites(&self) -> Option<&dyn Favorites> {
            if self.favorites {
                Some(self)
            } else {
                None
            }
        }
    }

    fn fake_registry(
        sources: Vec<Arc<FakeSource>>,
        order: &[&str],
        disabled: &[&str],
    ) -> Arc<SourceRegistry> {
        let sources: Vec<Arc<dyn Source>> = sources
            .into_iter()
            .map(|source| source as Arc<dyn Source>)
            .collect();
        let section = SourcesConfig {
            order: order.iter().map(|key| (*key).to_string()).collect(),
            disabled: disabled.iter().map(|key| (*key).to_string()).collect(),
            default: order.first().copied().unwrap_or_default().to_string(),
        };
        Arc::new(SourceRegistry::with_sources(sources, None, &section))
    }

    fn fake_hits(key: &str, title: &str) -> SearchHits {
        SearchHits {
            tracks: vec![TrackSummary::new(
                TrackRef::new(key, "1").unwrap(),
                title,
                "Fake artist",
                1,
            )],
            albums: Vec::new(),
            artists: Vec::new(),
            genres: Vec::new(),
            corrected: None,
        }
    }

    #[tokio::test]
    async fn generic_track_summaries_keep_input_order_across_sources() {
        let first = Arc::new(FakeSource::new("a").knows(&["a:1", "a:2"]));
        let second = Arc::new(FakeSource::new("b").knows(&["b:1"]));
        let disabled = Arc::new(FakeSource::new("off").knows(&["off:1"]));
        let registry = fake_registry(
            vec![first.clone(), second.clone(), disabled.clone()],
            &["a", "b", "off"],
            &["off"],
        );
        let refs = [
            TrackRef::parse("a:1").unwrap(),
            TrackRef::parse("b:1").unwrap(),
            TrackRef::parse("missing:1").unwrap(),
            TrackRef::parse("a:2").unwrap(),
            TrackRef::parse("off:1").unwrap(),
        ];
        let summaries = summaries_by_source(&registry, &refs).await.unwrap();

        assert_eq!(summaries.len(), refs.len());
        assert_eq!(summaries[0].as_ref().unwrap().title, "a 1");
        assert_eq!(summaries[1].as_ref().unwrap().title, "b 1");
        assert!(summaries[2].is_none(), "an unknown source is None");
        assert_eq!(summaries[3].as_ref().unwrap().title, "a 2");
        assert!(summaries[4].is_none(), "a disabled source is None");

        let calls = first.summary_calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "one call per source");
        assert_eq!(calls[0], vec![refs[0].clone(), refs[3].clone()]);
        drop(calls);
        let calls = second.summary_calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0], vec![refs[1].clone()]);
        drop(calls);
        assert!(
            disabled.summary_calls.lock().unwrap().is_empty(),
            "a disabled source is never called"
        );
    }

    #[tokio::test]
    async fn a_source_error_fails_the_summary_batch() {
        let mut broken = FakeSource::new("bad").knows(&["bad:1"]);
        broken.summary_error = Some(SourceError::Network("down".into()));
        let registry = fake_registry(vec![Arc::new(broken)], &["bad"], &[]);
        let error = summaries_by_source(&registry, &[TrackRef::parse("bad:1").unwrap()])
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SourceFailure {
                source: "bad".into(),
                error: SourceError::Network("down".into()),
            },
            "the failure names its source, for AppState::source_failed"
        );
    }

    #[tokio::test]
    async fn search_source_refuses_unknown_disabled_and_searchless_sources() {
        let searching = Arc::new(FakeSource::new("search").with_search(fake_hits("search", "S")));
        let plain = Arc::new(FakeSource::new("plain"));
        let disabled = Arc::new(FakeSource::new("off").with_search(fake_hits("off", "O")));
        let registry = fake_registry(
            vec![searching.clone(), plain, disabled],
            &["search", "plain", "off"],
            &["off"],
        );

        let hits = search_one_source(&registry, &SourceKey::new("search").unwrap(), "q", 0)
            .await
            .unwrap();
        assert_eq!(hits.tracks[0].title, "S");
        let limits = searching
            .search
            .as_ref()
            .unwrap()
            .limits
            .lock()
            .unwrap()
            .clone();
        assert_eq!(limits, vec![1], "a zero limit becomes the 1 lower bound");

        for (key, text) in [
            ("nope", "unknown source"),
            ("off", "disabled"),
            ("plain", "no search"),
        ] {
            let error = search_one_source(&registry, &SourceKey::new(key).unwrap(), "q", 10)
                .await
                .unwrap_err();
            assert!(
                matches!(error, SourceCallError::Refused(_)),
                "{key}: {error}"
            );
            assert!(error.to_string().contains(text), "{key}: {error}");
        }
    }

    #[tokio::test]
    async fn a_failing_search_names_its_source() {
        let broken = Arc::new(
            FakeSource::new("bad")
                .with_search(fake_hits("bad", "B"))
                .failing(),
        );
        let registry = fake_registry(vec![broken], &["bad"], &[]);
        let error = search_one_source(&registry, &SourceKey::new("bad").unwrap(), "q", 10)
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SourceCallError::Failed(SourceFailure {
                source: "bad".into(),
                error: SourceError::Network("the fake search failed".into()),
            })
        );
    }

    #[tokio::test]
    async fn a_not_ready_source_is_left_out_of_top_but_answers_its_own_tab() {
        let mut signed_out = FakeSource::new("out").with_search(fake_hits("out", "O"));
        signed_out.state = SourceState::SignedOut;
        let signed_out = Arc::new(signed_out);
        let ready = Arc::new(FakeSource::new("a").with_search(fake_hits("a", "A")));
        let registry = fake_registry(vec![signed_out.clone(), ready], &["out", "a"], &[]);

        let (hits, failures) = search_all_sources(&registry, "q", 10).await;
        let sources: Vec<&str> = hits.iter().map(|entry| entry.source.as_str()).collect();
        assert_eq!(sources, ["a"]);
        assert!(failures.is_empty(), "a source left out is not a failure");
        assert!(
            signed_out
                .search
                .as_ref()
                .unwrap()
                .limits
                .lock()
                .unwrap()
                .is_empty(),
            "Top never asks a signed-out source"
        );

        search_one_source(&registry, &SourceKey::new("out").unwrap(), "q", 10)
            .await
            .unwrap();
        assert_eq!(
            signed_out
                .search
                .as_ref()
                .unwrap()
                .limits
                .lock()
                .unwrap()
                .len(),
            1,
            "the source's own tab still asks it"
        );
    }

    #[tokio::test]
    async fn search_top_only_answers_enabled_search_sources_in_order() {
        let first = Arc::new(FakeSource::new("a").with_search(fake_hits("a", "A")));
        let broken = Arc::new(
            FakeSource::new("bad")
                .with_search(fake_hits("bad", "B"))
                .failing(),
        );
        let disabled = Arc::new(FakeSource::new("off").with_search(fake_hits("off", "O")));
        let plain = Arc::new(FakeSource::new("plain"));
        let last = Arc::new(FakeSource::new("c").with_search(fake_hits("c", "C")));
        let registry = fake_registry(
            vec![first, broken, disabled, plain, last],
            &["a", "bad", "off", "plain", "c"],
            &["off"],
        );

        let (answer, failures) = search_all_sources(&registry, "q", 10).await;
        let sources: Vec<&str> = answer.iter().map(|entry| entry.source.as_str()).collect();
        assert_eq!(
            sources,
            ["a", "c"],
            "a failing, a disabled and a searchless source are left out"
        );
        assert_eq!(
            failures,
            vec![SourceFailure {
                source: "bad".into(),
                error: SourceError::Network("the fake search failed".into()),
            }],
            "the failure is handed back for AppState::source_failed"
        );
    }

    #[tokio::test]
    async fn search_top_runs_sources_concurrently_and_keeps_order() {
        let release = Arc::new(Notify::new());
        let mut slow = FakeSource::new("slow").with_search(fake_hits("slow", "S"));
        slow.search.as_mut().unwrap().wait_for = Some(Arc::clone(&release));
        let mut fast = FakeSource::new("fast").with_search(fake_hits("fast", "F"));
        fast.search.as_mut().unwrap().release = Some(Arc::clone(&release));
        let registry = fake_registry(vec![Arc::new(slow), Arc::new(fast)], &["slow", "fast"], &[]);

        let (answer, _) = tokio::time::timeout(
            Duration::from_secs(5),
            search_all_sources(&registry, "q", 10),
        )
        .await
        .expect("both sources must be polled at once");
        let sources: Vec<&str> = answer.iter().map(|entry| entry.source.as_str()).collect();
        assert_eq!(
            sources,
            ["slow", "fast"],
            "registry order survives a source that finishes first"
        );
    }

    #[tokio::test]
    async fn the_search_limit_is_clamped_once_for_every_path() {
        let source = Arc::new(FakeSource::new("a").with_search(fake_hits("a", "A")));
        let registry = fake_registry(vec![source.clone()], &["a"], &[]);
        let key = SourceKey::new("a").unwrap();

        search_one_source(&registry, &key, "q", 0).await.unwrap();
        search_one_source(&registry, &key, "q", 999).await.unwrap();
        search_all_sources(&registry, "q", 0).await;
        search_all_sources(&registry, "q", 999).await;

        let limits = source
            .search
            .as_ref()
            .unwrap()
            .limits
            .lock()
            .unwrap()
            .clone();
        assert_eq!(limits, vec![1, 50, 1, 50]);
    }

    #[tokio::test]
    async fn set_favorite_dispatches_by_kind_and_ref_source() {
        let source = Arc::new(FakeSource::new("a").with_favorites());
        let registry = fake_registry(vec![source.clone()], &["a"], &[]);

        for (target, favorite) in [
            (
                FavoriteTarget::Track {
                    reference: TrackRef::new("a", "1").unwrap(),
                },
                true,
            ),
            (
                FavoriteTarget::Album {
                    reference: AlbumRef::new("a", "2").unwrap(),
                },
                false,
            ),
            (
                FavoriteTarget::Artist {
                    reference: ArtistRef::new("a", "3").unwrap(),
                },
                true,
            ),
        ] {
            write_favorite(&registry, &target, favorite).await.unwrap();
        }

        let calls = source.favorite_calls.lock().unwrap().clone();
        assert_eq!(
            calls,
            vec![
                ("track:a:1".to_string(), true),
                ("album:a:2".to_string(), false),
                ("artist:a:3".to_string(), true),
            ]
        );
    }

    #[tokio::test]
    async fn set_favorite_refuses_unknown_disabled_and_favoriteless_sources() {
        let plain = Arc::new(FakeSource::new("plain"));
        let disabled = Arc::new(FakeSource::new("off").with_favorites());
        let registry = fake_registry(vec![plain, disabled], &["plain", "off"], &["off"]);

        for (key, text) in [
            ("nope", "unknown source"),
            ("off", "disabled"),
            ("plain", "no favorites"),
        ] {
            let target = FavoriteTarget::Track {
                reference: TrackRef::new(key, "1").unwrap(),
            };
            let error = write_favorite(&registry, &target, true).await.unwrap_err();
            assert!(
                matches!(error, SourceCallError::Refused(_)),
                "{key}: {error}"
            );
            assert!(error.to_string().contains(text), "{key}: {error}");
        }
    }

    #[tokio::test]
    async fn a_failing_favorite_write_names_its_source() {
        let mut source = FakeSource::new("a").with_favorites();
        source.favorite_error = Some(SourceError::Auth("expired".into()));
        let registry = fake_registry(vec![Arc::new(source)], &["a"], &[]);
        let target = FavoriteTarget::Track {
            reference: TrackRef::new("a", "1").unwrap(),
        };
        let error = write_favorite(&registry, &target, true).await.unwrap_err();
        assert_eq!(
            error,
            SourceCallError::Failed(SourceFailure {
                source: "a".into(),
                error: SourceError::Auth("expired".into()),
            })
        );
    }

    #[test]
    fn the_generic_and_tidal_favorite_paths_build_the_same_change() {
        assert_eq!(
            FavoriteTarget::Track {
                reference: TrackRef::tidal(5),
            }
            .change(true),
            FavoriteChange::track(5, true)
        );
        assert_eq!(
            FavoriteTarget::Album {
                reference: AlbumRef::tidal(6),
            }
            .change(false),
            FavoriteChange::album(6, false)
        );
        assert_eq!(
            FavoriteTarget::Artist {
                reference: ArtistRef::tidal(7),
            }
            .change(true),
            FavoriteChange::artist(7, true)
        );
        assert_eq!(
            serde_json::to_value(FavoriteChange::track(5, true)).unwrap(),
            serde_json::json!({ "kind": "track", "id": "tidal:5", "favorite": true })
        );
    }

    #[tokio::test]
    async fn get_favorite_refs_answers_what_the_source_holds() {
        let set = FavoriteRefs {
            tracks: vec![TrackRef::parse("fav:1").unwrap()],
            albums: vec![AlbumRef::parse("fav:2").unwrap()],
            artists: vec![ArtistRef::parse("fav:3").unwrap()],
        };
        let source = Arc::new(FakeSource::new("fav").with_favorite_set(set.clone()));
        let registry = fake_registry(vec![source], &["fav"], &[]);
        let answer = favorite_refs_of(&registry, &SourceKey::new("fav").unwrap())
            .await
            .unwrap();
        assert_eq!(answer, set);
    }

    #[tokio::test]
    async fn get_favorite_refs_refuses_unknown_disabled_and_favoriteless_sources() {
        let favorites = Arc::new(FakeSource::new("fav").with_favorites());
        let plain = Arc::new(FakeSource::new("plain"));
        let disabled = Arc::new(FakeSource::new("off").with_favorites());
        let registry = fake_registry(
            vec![favorites, plain, disabled],
            &["fav", "plain", "off"],
            &["off"],
        );
        for (key, text) in [
            ("nope", "unknown source"),
            ("off", "disabled"),
            ("plain", "has no favorites"),
        ] {
            let error = favorite_refs_of(&registry, &SourceKey::new(key).unwrap())
                .await
                .unwrap_err();
            assert!(
                matches!(error, SourceCallError::Refused(_)),
                "{key}: {error}"
            );
            assert!(error.to_string().contains(text), "{key}: {error}");
        }
    }

    #[tokio::test]
    async fn a_failing_favorites_read_names_its_source() {
        let mut broken = FakeSource::new("bad").with_favorites();
        broken.favorite_error = Some(SourceError::Other("the fake read failed".into()));
        let registry = fake_registry(vec![Arc::new(broken)], &["bad"], &[]);
        let error = favorite_refs_of(&registry, &SourceKey::new("bad").unwrap())
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SourceCallError::Failed(SourceFailure {
                source: "bad".into(),
                error: SourceError::Other("the fake read failed".into()),
            })
        );
    }

    #[test]
    fn favorite_target_pins_its_tagged_json() {
        for (target, value) in [
            (
                FavoriteTarget::Track {
                    reference: TrackRef::tidal(1),
                },
                serde_json::json!({ "kind": "track", "ref": "tidal:1" }),
            ),
            (
                FavoriteTarget::Album {
                    reference: AlbumRef::tidal(2),
                },
                serde_json::json!({ "kind": "album", "ref": "tidal:2" }),
            ),
            (
                FavoriteTarget::Artist {
                    reference: ArtistRef::tidal(3),
                },
                serde_json::json!({ "kind": "artist", "ref": "tidal:3" }),
            ),
        ] {
            assert_eq!(serde_json::to_value(&target).unwrap(), value);
            assert_eq!(
                serde_json::from_value::<FavoriteTarget>(value).unwrap(),
                target
            );
        }
    }

    #[test]
    fn library_page_clamps_the_limit_and_keeps_the_offset() {
        assert_eq!(
            library_page(Page {
                offset: 40,
                limit: 0
            }),
            Page {
                offset: 40,
                limit: 1
            }
        );
        assert_eq!(
            library_page(Page {
                offset: 0,
                limit: 200
            }),
            Page {
                offset: 0,
                limit: 200
            }
        );
        assert_eq!(
            library_page(Page {
                offset: 0,
                limit: 201
            })
            .limit,
            200
        );
        assert_eq!(
            library_page(Page {
                offset: u32::MAX,
                limit: u32::MAX
            }),
            Page {
                offset: u32::MAX,
                limit: 200
            }
        );
    }

    #[test]
    fn library_text_is_bounded_in_characters_and_refused_not_cut() {
        let longest = "é".repeat(LIBRARY_TEXT_MAX_CHARS);
        assert!(
            library_text("filter", &longest).is_ok(),
            "200 characters fit, whatever their bytes"
        );
        let too_long = "é".repeat(LIBRARY_TEXT_MAX_CHARS + 1);
        assert_eq!(
            library_text("filter", &too_long),
            Err("filter must be at most 200 characters".to_string())
        );
    }

    #[test]
    fn library_queries_are_bounded_before_a_source_sees_them() {
        let wide = Page {
            offset: 5,
            limit: 999,
        };
        let albums = bounded_album_query(AlbumQuery {
            sort: AlbumSort::Year,
            direction: SortDirection::Ascending,
            genres: vec!["Jazz".into()],
            page: wide,
        })
        .unwrap();
        assert_eq!(
            albums.page,
            Page {
                offset: 5,
                limit: 200
            }
        );
        assert!(bounded_album_query(AlbumQuery {
            sort: AlbumSort::Year,
            direction: SortDirection::Ascending,
            genres: vec!["g".repeat(201)],
            page: wide,
        })
        .unwrap_err()
        .contains("genre"));

        let of_artists = |genres| {
            bounded_artist_query(ArtistQuery {
                include_track_artists: true,
                sort: oxitide_core::ArtistSort::Name,
                genres,
                page: wide,
            })
        };
        assert_eq!(
            of_artists(Vec::new()).unwrap().page,
            Page {
                offset: 5,
                limit: 200
            }
        );
        assert!(of_artists(vec!["g".to_string(); LIBRARY_GENRES_MAX]).is_ok());
        assert!(of_artists(vec!["g".to_string(); LIBRARY_GENRES_MAX + 1])
            .unwrap_err()
            .contains("20 genres"));

        let tracks = bounded_track_query(TrackQuery {
            sort: TrackSort::Title,
            direction: SortDirection::Descending,
            filter: Some("f".repeat(201)),
            artist: None,
            album: None,
            genres: Vec::new(),
            page: wide,
        });
        assert_eq!(
            tracks,
            Err("filter must be at most 200 characters".to_string())
        );
        let tracks = bounded_track_query(TrackQuery {
            sort: TrackSort::Title,
            direction: SortDirection::Descending,
            filter: None,
            artist: None,
            album: None,
            genres: vec!["Rock".into(), "g".repeat(201)],
            page: wide,
        });
        assert_eq!(
            tracks,
            Err("genre must be at most 200 characters".to_string())
        );
        assert!(library_genre_names(&vec!["Rock".to_string(); LIBRARY_GENRES_MAX]).is_ok());
        assert_eq!(
            library_genre_names(&vec!["Rock".to_string(); LIBRARY_GENRES_MAX + 1]),
            Err("at most 20 genres at once".to_string())
        );
    }

    #[test]
    fn folder_ids_are_bounded_in_bytes_and_the_roots_pass() {
        assert_eq!(bounded_folder_id(None), Ok(None));
        let longest = "a".repeat(LIBRARY_FOLDER_ID_MAX_BYTES);
        assert_eq!(bounded_folder_id(Some(longest.clone())), Ok(Some(longest)));
        assert_eq!(
            bounded_folder_id(Some("a".repeat(LIBRARY_FOLDER_ID_MAX_BYTES + 1))),
            Err("folder id must be at most 8192 bytes".to_string())
        );
    }

    #[tokio::test]
    async fn library_reads_reach_the_named_source_with_bounded_queries() {
        let local = Arc::new(FakeSource::new("local").with_library());
        let registry = fake_registry(vec![local.clone()], &["local"], &[]);
        let key = SourceKey::new("local").unwrap();
        let wide = Page {
            offset: 40,
            limit: 999,
        };

        let albums = albums_of(
            &registry,
            &key,
            AlbumQuery {
                sort: AlbumSort::Title,
                direction: SortDirection::Ascending,
                genres: vec!["Jazz".into()],
                page: wide,
            },
        )
        .await
        .unwrap();
        assert_eq!(albums.total, 1);
        artists_of(
            &registry,
            &key,
            ArtistQuery {
                include_track_artists: true,
                sort: oxitide_core::ArtistSort::Name,
                genres: Vec::new(),
                page: Page {
                    offset: 40,
                    limit: 0,
                },
            },
        )
        .await
        .unwrap();
        tracks_of(
            &registry,
            &key,
            TrackQuery {
                sort: TrackSort::Album,
                direction: SortDirection::Descending,
                filter: Some("prodigy".into()),
                artist: Some(ArtistRef::new("local", "3").unwrap()),
                album: None,
                genres: Vec::new(),
                page: wide,
            },
        )
        .await
        .unwrap();
        genres_of(&registry, &key, &[]).await.unwrap();
        folder_of(&registry, &key, None, wide).await.unwrap();
        folder_of(
            &registry,
            &key,
            Some("abc".into()),
            Page {
                offset: 0,
                limit: 1,
            },
        )
        .await
        .unwrap();

        assert_eq!(
            local.library_calls(),
            [
                "albums [\"Jazz\"] 40 200",
                "artists true 40 1",
                "tracks Some(\"prodigy\") Some(\"local:3\") None 40 200",
                "genres",
                "folder None 40 200",
                "folder Some(\"abc\") 0 1",
            ]
        );
    }

    #[tokio::test]
    async fn library_album_and_artist_are_answered_by_their_refs_source() {
        let local = Arc::new(FakeSource::new("local").with_library());
        let registry = fake_registry(vec![local.clone()], &["local"], &[]);
        let album = album_of(&registry, &AlbumRef::new("local", "2").unwrap())
            .await
            .unwrap();
        assert_eq!(album.album.album, AlbumRef::new("local", "2").unwrap());
        let artist = artist_of(&registry, &ArtistRef::new("local", "3").unwrap())
            .await
            .unwrap();
        assert_eq!(artist.artist.artist, ArtistRef::new("local", "3").unwrap());
        assert_eq!(local.library_calls(), ["album local:2", "artist local:3"]);
    }

    #[tokio::test]
    async fn library_reads_refuse_unknown_disabled_and_libraryless_sources_by_name() {
        let plain = Arc::new(FakeSource::new("plain").with_search(fake_hits("plain", "P")));
        let off = Arc::new(FakeSource::new("off").with_library());
        let registry = fake_registry(vec![plain, off], &["plain", "off"], &["off"]);
        let page = Page {
            offset: 0,
            limit: 10,
        };
        for (key, text) in [
            ("nope", "unknown source"),
            ("off", "disabled"),
            ("plain", "has no library"),
        ] {
            let source = SourceKey::new(key).unwrap();
            let errors = [
                albums_of(
                    &registry,
                    &source,
                    AlbumQuery {
                        sort: AlbumSort::Title,
                        direction: SortDirection::Ascending,
                        genres: Vec::new(),
                        page,
                    },
                )
                .await
                .unwrap_err(),
                artists_of(
                    &registry,
                    &source,
                    ArtistQuery {
                        include_track_artists: false,
                        sort: oxitide_core::ArtistSort::Name,
                        genres: Vec::new(),
                        page,
                    },
                )
                .await
                .unwrap_err(),
                tracks_of(
                    &registry,
                    &source,
                    TrackQuery {
                        sort: TrackSort::Title,
                        direction: SortDirection::Ascending,
                        filter: None,
                        artist: None,
                        album: None,
                        genres: Vec::new(),
                        page,
                    },
                )
                .await
                .unwrap_err(),
                genres_of(&registry, &source, &[]).await.unwrap_err(),
                folder_of(&registry, &source, None, page).await.unwrap_err(),
                album_of(&registry, &AlbumRef::new(key, "1").unwrap())
                    .await
                    .unwrap_err(),
                artist_of(&registry, &ArtistRef::new(key, "1").unwrap())
                    .await
                    .unwrap_err(),
            ];
            for error in errors {
                assert!(
                    matches!(error, SourceCallError::Refused(_)),
                    "{key}: {error}"
                );
                assert!(error.to_string().contains(text), "{key}: {error}");
            }
        }
    }

    #[tokio::test]
    async fn an_overlong_filter_is_refused_before_the_source_is_asked() {
        let local = Arc::new(FakeSource::new("local").with_library());
        let registry = fake_registry(vec![local.clone()], &["local"], &[]);
        let error = tracks_of(
            &registry,
            &SourceKey::new("local").unwrap(),
            TrackQuery {
                sort: TrackSort::Title,
                direction: SortDirection::Ascending,
                filter: Some("f".repeat(201)),
                artist: None,
                album: None,
                genres: Vec::new(),
                page: Page {
                    offset: 0,
                    limit: 10,
                },
            },
        )
        .await
        .unwrap_err();
        assert_eq!(
            error,
            SourceCallError::Refused("filter must be at most 200 characters".into())
        );
        assert!(local.library_calls().is_empty());
    }

    #[tokio::test]
    async fn a_failing_library_read_names_its_source() {
        let broken =
            Arc::new(FakeSource::new("bad").failing_library(SourceError::Auth("expired".into())));
        let registry = fake_registry(vec![broken], &["bad"], &[]);
        let error = genres_of(&registry, &SourceKey::new("bad").unwrap(), &[])
            .await
            .unwrap_err();
        assert_eq!(
            error,
            SourceCallError::Failed(SourceFailure {
                source: "bad".into(),
                error: SourceError::Auth("expired".into()),
            })
        );
    }

    #[test]
    fn source_hits_pins_its_json() {
        let hits = SourceHits {
            source: SourceKey::new("tidal").unwrap(),
            hits: SearchHits {
                tracks: vec![TrackSummary::new(TrackRef::tidal(1), "T", "A", 1)],
                albums: Vec::new(),
                artists: Vec::new(),
                genres: Vec::new(),
                corrected: None,
            },
        };
        assert_eq!(
            serde_json::to_value(&hits).unwrap(),
            serde_json::json!({
                "source": "tidal",
                "hits": {
                    "tracks": [{
                        "track": "tidal:1",
                        "title": "T",
                        "artist": "A",
                        "duration_secs": 1,
                        "available": true,
                    }],
                    "albums": [],
                    "artists": [],
                    "genres": [],
                },
            })
        );
    }
}
