//! The remote's RPC surface (spec §6.3, RM-D5–RM-D7). `parse` turns a wire
//! call into a typed `RemoteCommand` and is the allowlist: a method it does
//! not know is unreachable. `execute` runs a command through the existing
//! `commands::*` functions, so filters and session handling apply unchanged.

use oxitide_audio::engine::EngineCmd;
use oxitide_audio::queue::{QueueItem, RepeatMode};
use oxitide_core::{
    AlbumQuery, AlbumRef, ArtRef, ArtistQuery, ArtistRef, Page, PlaylistRef, SourceKey, TrackQuery,
    TrackRef,
};
use oxitide_tidal::models::ArtistDiscography;
use oxitide_tidal::pages::is_page_path;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager, Runtime};

use super::outputs;
use crate::commands::{self, FavoriteTarget, PageTrackDto};
use crate::sleep_timer::{self, SleepRequest};
use crate::state::AppState;

/// Largest page a paged method may request.
pub const MAX_PAGE_LIMIT: u32 = 200;
/// Most track ids / queue items one playback or queue call may carry.
pub const MAX_PLAY_ITEMS: usize = 5000;
/// Longest search text a phone may send; a query is a search box's line, not
/// a payload.
pub const MAX_SEARCH_QUERY_CHARS: usize = 200;
/// Responses above this size are refused (use the paged methods).
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

/// Every method a paired phone may call; `parse` refuses anything else.
/// Some are remote-only (no desktop command of that name, `REMOTE_ONLY` in the
/// tests).
pub const ALLOWLIST: &[&str] = &[
    // Transport
    "play_pause",
    "next",
    "prev",
    "seek",
    "set_volume",
    "set_shuffle",
    "set_repeat",
    "fade_and_pause",
    "retry",
    // The sleep timer the PC shows too (RM2-D28); the state carries it.
    "set_sleep_timer",
    // Playback start
    "play_track_ids",
    "play_page_items",
    // Ready-made queue items (a Local list, V2-D13): the same guards as `queue_add`'s.
    "play_tracks",
    // Queue
    "queue_add",
    "queue_play_next",
    "queue_remove",
    "queue_reorder",
    "queue_clear",
    // *Undo* of a removal (RM2-D29), with `queue_add`'s guards on what it carries.
    "queue_insert",
    // Only what comes next; `queue_clear` takes the playing track too.
    "queue_clear_next",
    // The whole queue as an OxiTide playlist: the phone sends its name, never the rows.
    "remote_save_queue",
    "get_queue_page",
    "queue_jump",
    // State
    "get_remote_state",
    // Sources (V2-D25); the setters stay desktop-only.
    "get_sources",
    // Generic search, summaries and likes (V2-D26).
    "get_track_summaries",
    "search_source",
    "search_top",
    "set_favorite",
    "get_favorite_refs",
    // Library reads (V2-D26): browsing. Every page and filter is bounded by
    // `commands::bounded_*`, the same bounds the desktop applies.
    "library_albums",
    "library_artists",
    "library_tracks",
    "library_genres",
    "library_folder",
    "library_album",
    "library_artist",
    // Local mixes (V2-D15, M6 T44): browsing and playing, like the library reads. The id is
    // bounded and the page clamped like `library_*`'s; they write nothing.
    "local_mixes",
    "local_mix",
    "local_artist_mix",
    // The feature-based mixes (V2-D15, M6 T46): reads over the stored analyses, bounded the
    // same way; nothing leaves the computer.
    "local_similar_mix",
    "local_sound_mixes",
    // OxiTide playlists (V2-D21, V2-D26): the reads mirror TIDAL's `get_user_playlists` and
    // `get_playlist_tracks_page` (the page is clamped like a library read's), and the add
    // mirrors `add_playlist_tracks`, with `queue_add`'s guards on the items it carries. The
    // other writes are desktop only (see `NOT_EXPOSED`).
    "oxitide_playlists",
    "oxitide_playlist",
    "oxitide_playlist_add",
    // Discovery
    "search",
    "get_home",
    "get_explore",
    "get_page",
    "get_for_you",
    "get_favorite_mixes",
    "get_mix",
    "get_track_radio",
    "get_artist_radio",
    "get_similar_artists",
    // Catalogue
    "get_album",
    "get_album_tracks",
    "get_album_info",
    "get_playlist",
    "get_playlist_tracks_page",
    "get_artist",
    "get_artist_page",
    "get_artist_top_tracks_page",
    "get_artist_albums_all",
    "get_track",
    "get_lyrics",
    "analyze_cover",
    // Library
    "get_favorite_tracks_page",
    "get_favorite_albums",
    "get_favorite_artists",
    "get_favorite_ids",
    "get_user_playlists",
    "get_collection_items",
    "get_history_page",
    // Writes
    "set_favorite_track",
    "set_favorite_album",
    "set_favorite_artist",
    "add_playlist_tracks",
    // TIDAL Connect (TC-D12), phone only: the known devices (one ≤ 5 s browse for their
    // ids), a cast to one of them (the PC checks the list itself) and its stop. Finding new
    // devices and the settings stay on the desktop.
    "remote_cast_devices",
    "remote_cast_to",
    "remote_stop_cast",
    // Which of the PC's outputs plays (RM2-D27), phone only: the devices that are there and
    // not hidden, and a pick checked against that list. Every setting stays on the desktop.
    "remote_outputs",
    "remote_set_output",
];

/// The error codes a cast command's failure keeps on its way to the phone (its *Play on*
/// words them); any other failure is `failed`.
const CAST_ERROR_CODES: &[&str] = &[
    "forbidden",
    "nothing_to_cast",
    "devices_off",
    "signed_out",
    "not_found",
    "certificate_rejected",
    "already_casting",
    "connect_changed",
];

/// The same for a pick of the PC's output (`outputs::check`).
const OUTPUT_ERROR_CODES: &[&str] = &["forbidden", "louder"];

/// The session seam's command type (RM-D12): one variant per allowlisted
/// method, parameters already validated.
#[derive(Debug, Clone)]
pub enum RemoteCommand {
    PlayPause,
    Next,
    Prev,
    Seek {
        position_ms: u64,
    },
    SetVolume {
        volume: f32,
    },
    SetShuffle {
        enabled: bool,
    },
    SetRepeat {
        mode: RepeatMode,
    },
    FadeAndPause {
        duration_ms: u64,
    },
    Retry,
    SetSleepTimer {
        request: SleepRequest,
    },
    PlayTrackIds {
        ids: Vec<u64>,
        start: usize,
        shuffle: Option<bool>,
    },
    PlayPageItems {
        items: Vec<PageTrackDto>,
        start: usize,
        shuffle: Option<bool>,
    },
    PlayTracks {
        items: Vec<QueueItem>,
        start: usize,
        shuffle: Option<bool>,
    },
    QueueAdd {
        items: Vec<QueueItem>,
    },
    QueuePlayNext {
        items: Vec<QueueItem>,
    },
    QueueRemove {
        index: usize,
    },
    QueueReorder {
        from: usize,
        to: usize,
    },
    QueueClear,
    QueueInsert {
        index: usize,
        items: Vec<QueueItem>,
    },
    QueueClearNext,
    RemoteSaveQueue {
        name: String,
    },
    GetQueuePage {
        offset: usize,
        limit: usize,
    },
    QueueJump {
        index: usize,
    },
    GetRemoteState,
    GetSources,
    GetTrackSummaries {
        refs: Vec<TrackRef>,
    },
    SearchSource {
        source: SourceKey,
        query: String,
        limit: u32,
    },
    SearchTop {
        query: String,
        limit: u32,
    },
    SetFavorite {
        item: FavoriteTarget,
        favorite: bool,
    },
    GetFavoriteRefs {
        source: SourceKey,
    },
    LibraryAlbums {
        source: SourceKey,
        query: AlbumQuery,
    },
    LibraryArtists {
        source: SourceKey,
        query: ArtistQuery,
    },
    LibraryTracks {
        source: SourceKey,
        query: TrackQuery,
    },
    LibraryGenres {
        source: SourceKey,
    },
    LibraryFolder {
        source: SourceKey,
        id: Option<String>,
        page: Page,
    },
    LibraryAlbum {
        album: AlbumRef,
    },
    LibraryArtist {
        artist: ArtistRef,
    },
    LocalMixes,
    LocalMix {
        id: String,
        page: Page,
        order: Option<crate::mixes::MixOrder>,
    },
    LocalArtistMix {
        artist_ref: ArtistRef,
        page: Page,
    },
    LocalSimilarMix {
        track_ref: TrackRef,
        page: Page,
    },
    LocalSoundMixes,
    OxitidePlaylists,
    OxitidePlaylist {
        id: PlaylistRef,
        page: Page,
    },
    OxitidePlaylistAdd {
        id: PlaylistRef,
        items: Vec<QueueItem>,
        position: Option<u32>,
    },
    Search {
        query: String,
    },
    GetHome,
    GetExplore,
    GetPage {
        path: String,
    },
    GetForYou,
    GetFavoriteMixes,
    GetMix {
        id: String,
    },
    GetTrackRadio {
        track_id: u64,
    },
    GetArtistRadio {
        artist_id: u64,
    },
    GetSimilarArtists {
        artist_id: u64,
    },
    GetAlbum {
        id: u64,
    },
    GetAlbumTracks {
        id: u64,
    },
    GetAlbumInfo {
        id: u64,
    },
    GetPlaylist {
        id: String,
    },
    GetPlaylistTracksPage {
        id: String,
        offset: u32,
        limit: u32,
    },
    GetArtist {
        id: u64,
    },
    GetArtistPage {
        artist_id: u64,
    },
    GetArtistTopTracksPage {
        artist_id: u64,
        limit: u32,
        offset: u32,
    },
    GetArtistAlbumsAll {
        artist_id: u64,
        filter: ArtistDiscography,
    },
    GetTrack {
        id: u64,
    },
    GetLyrics {
        track_id: TrackRef,
        title: String,
        artist: String,
        album: Option<String>,
        duration_secs: u64,
    },
    AnalyzeCover {
        uuid: ArtRef,
        theme: crate::palette::Room,
    },
    GetFavoriteTracksPage {
        offset: u32,
        limit: u32,
    },
    GetFavoriteAlbums,
    GetFavoriteArtists,
    GetFavoriteIds,
    GetUserPlaylists,
    GetCollectionItems {
        folder_id: Option<String>,
        order: Option<String>,
    },
    GetHistoryPage {
        offset: usize,
        limit: usize,
    },
    SetFavoriteTrack {
        track_id: u64,
        favorite: bool,
    },
    SetFavoriteAlbum {
        album_id: u64,
        favorite: bool,
    },
    SetFavoriteArtist {
        artist_id: u64,
        favorite: bool,
    },
    AddPlaylistTracks {
        id: String,
        track_ids: Vec<u64>,
        allow_duplicates: bool,
    },
    RemoteCastDevices,
    RemoteCastTo {
        device_id: String,
    },
    RemoteStopCast,
    RemoteOutputs,
    RemoteSetOutput {
        id: String,
        full_volume: bool,
    },
}

impl RemoteCommand {
    /// The codes a failure of this command keeps on its way to the phone, which words
    /// them (`command_error`).
    pub fn error_codes(&self) -> &'static [&'static str] {
        match self {
            Self::RemoteCastDevices | Self::RemoteCastTo { .. } | Self::RemoteStopCast => {
                CAST_ERROR_CODES
            }
            Self::RemoteOutputs | Self::RemoteSetOutput { .. } => OUTPUT_ERROR_CODES,
            _ => &[],
        }
    }
}

/// A command's failure for the wire. Its `<code>: <message>` keeps the code when it is one
/// of the command's `codes` (`RemoteCommand::error_codes`); everything else is `failed`.
pub fn command_error(codes: &'static [&'static str], message: String) -> RpcError {
    if let Some((code, rest)) = message.split_once(": ") {
        if let Some(code) = codes.iter().find(|known| **known == code) {
            return RpcError::new(code, rest);
        }
    }
    RpcError::new("failed", message)
}

/// The longest device id a phone may send (a TXT `id` is short).
const MAX_DEVICE_ID_BYTES: usize = 256;
/// The longest output id: Windows endpoint ids and ASIO driver names stay far below.
const MAX_OUTPUT_ID_BYTES: usize = 1024;

/// A failed call, sent as `"<code>: <message>"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RpcError {
    pub code: &'static str,
    pub message: String,
}

impl RpcError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn bad_params(message: impl Into<String>) -> Self {
        Self::new("bad_params", message)
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

/// `POST /api/rpc` body.
#[derive(Debug, Deserialize)]
pub struct RpcRequest {
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// `POST /api/rpc` response.
#[derive(Debug, Serialize)]
pub struct RpcResponse {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RpcResponse {
    pub fn ok(result: Value) -> Self {
        Self {
            ok: true,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(error: &RpcError) -> Self {
        Self {
            ok: false,
            result: None,
            error: Some(error.to_string()),
        }
    }
}

fn from_params<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    let params = if params.is_null() {
        Value::Object(Default::default())
    } else {
        params
    };
    serde_json::from_value(params).map_err(|e| RpcError::bad_params(e.to_string()))
}

/// Deserialize camelCase params into the named snake_case bindings.
macro_rules! args {
    ($params:expr, { $($field:ident : $ty:ty),+ $(,)? }) => {{
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Args { $($field: $ty),+ }
        let Args { $($field),+ } = from_params::<Args>($params)?;
        ($($field),+)
    }};
}

fn page_limit<T: Into<u64> + Copy>(limit: T) -> Result<T, RpcError> {
    if limit.into() > MAX_PAGE_LIMIT as u64 {
        return Err(RpcError::bad_params(format!(
            "limit must be at most {MAX_PAGE_LIMIT}"
        )));
    }
    Ok(limit)
}

fn bounded<T>(items: Vec<T>) -> Result<Vec<T>, RpcError> {
    if items.len() > MAX_PLAY_ITEMS {
        return Err(RpcError::bad_params(format!(
            "at most {MAX_PLAY_ITEMS} items per call"
        )));
    }
    Ok(items)
}

fn search_query(query: String) -> Result<String, RpcError> {
    if query.chars().count() > MAX_SEARCH_QUERY_CHARS {
        return Err(RpcError::bad_params(format!(
            "query must be at most {MAX_SEARCH_QUERY_CHARS} characters"
        )));
    }
    Ok(query)
}

/// A playlist, mix or folder id as TIDAL issues them (UUIDs, hex mix ids,
/// `root`). Playlist ids are spliced into API paths, so a phone must not be
/// able to send `/`, `..`, `?` or `#` and reach an endpoint off the allowlist.
fn is_safe_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn safe_id(id: String) -> Result<String, RpcError> {
    if is_safe_id(&id) {
        Ok(id)
    } else {
        Err(RpcError::bad_params("not a TIDAL id"))
    }
}

/// Covers a phone sends ride into the desktop queue, the media overlay (which
/// fetches them), Discord presence (which publishes them), and history. The
/// one artwork rule in `media_controls` keeps only TIDAL image ids and TIDAL
/// CDN URLs (mix artwork lives on `images.tidal.com`); anything else is
/// dropped. One exception: a `local:` cover whose id is a content hash in the
/// form the scanner writes. It names an image of the Local library by hash and
/// nothing else; the desktop looks it up in its own index, and no surface
/// publishes it (`cover_url` still refuses it, so Discord and the media
/// overlay never see one).
fn trusted_cover(cover: Option<ArtRef>) -> Option<ArtRef> {
    cover.filter(|cover| {
        crate::media_controls::cover_url(cover, 320).is_some()
            || (cover.is_source("local") && crate::local_art::valid_id(cover.id()))
    })
}

/// Queue items as a phone may send them: at most `MAX_PLAY_ITEMS`, and only a trusted cover.
fn trusted_items(items: Vec<QueueItem>) -> Result<Vec<QueueItem>, RpcError> {
    Ok(bounded(items)?
        .into_iter()
        .map(|item| QueueItem {
            cover: trusted_cover(item.cover),
            ..item
        })
        .collect())
}

/// A library page for the phone: `limit` in 1..=`MAX_PAGE_LIMIT`. The desktop takes larger
/// ones (`commands::LIBRARY_PAGE_MAX`); these go over the network in one message.
fn phone_page(page: Page) -> Page {
    Page {
        offset: page.offset,
        limit: page.limit.clamp(1, MAX_PAGE_LIMIT),
    }
}

/// The allowlist: map a wire call to a command or refuse it.
pub fn parse(method: &str, params: Value) -> Result<RemoteCommand, RpcError> {
    use RemoteCommand as C;
    if !ALLOWLIST.contains(&method) {
        return Err(RpcError::new("unknown_method", method.to_string()));
    }
    Ok(match method {
        "play_pause" => C::PlayPause,
        "next" => C::Next,
        "prev" => C::Prev,
        "seek" => C::Seek {
            position_ms: args!(params, { position_ms: u64 }),
        },
        "set_volume" => {
            let volume = args!(params, { volume: f32 });
            if !volume.is_finite() {
                return Err(RpcError::bad_params("volume must be a number"));
            }
            C::SetVolume {
                volume: volume.clamp(0.0, 1.0),
            }
        }
        "set_shuffle" => C::SetShuffle {
            enabled: args!(params, { enabled: bool }),
        },
        "set_repeat" => C::SetRepeat {
            mode: args!(params, { mode: RepeatMode }),
        },
        "fade_and_pause" => C::FadeAndPause {
            duration_ms: args!(params, { duration_ms: u64 }),
        },
        "retry" => C::Retry,
        "set_sleep_timer" => {
            let (minutes, end_of_track) =
                args!(params, { minutes: Option<u32>, end_of_track: Option<bool> });
            C::SetSleepTimer {
                request: SleepRequest::from_args(minutes, end_of_track)
                    .map_err(RpcError::bad_params)?,
            }
        }
        "play_track_ids" => {
            let (ids, start, shuffle) =
                args!(params, { ids: Vec<u64>, start: usize, shuffle: Option<bool> });
            C::PlayTrackIds {
                ids: bounded(ids)?,
                start,
                shuffle,
            }
        }
        "play_page_items" => {
            let (items, start, shuffle) =
                args!(params, { items: Vec<PageTrackDto>, start: usize, shuffle: Option<bool> });
            let items = bounded(items)?
                .into_iter()
                .map(|item| PageTrackDto {
                    cover: trusted_cover(item.cover.as_deref().and_then(ArtRef::from_legacy_str))
                        .map(|cover| cover.as_str().to_string()),
                    ..item
                })
                .collect();
            C::PlayPageItems {
                items,
                start,
                shuffle,
            }
        }
        "play_tracks" => {
            let (items, start, shuffle) =
                args!(params, { items: Vec<QueueItem>, start: usize, shuffle: Option<bool> });
            C::PlayTracks {
                items: trusted_items(items)?,
                start,
                shuffle,
            }
        }
        "queue_add" | "queue_play_next" => {
            let items = trusted_items(args!(params, { items: Vec<QueueItem> }))?;
            if method == "queue_add" {
                C::QueueAdd { items }
            } else {
                C::QueuePlayNext { items }
            }
        }
        "queue_remove" => C::QueueRemove {
            index: args!(params, { index: usize }),
        },
        "queue_reorder" => {
            let (from, to) = args!(params, { from: usize, to: usize });
            C::QueueReorder { from, to }
        }
        "queue_clear" => C::QueueClear,
        "queue_insert" => {
            let (index, items) = args!(params, { index: usize, items: Vec<QueueItem> });
            C::QueueInsert {
                index,
                items: trusted_items(items)?,
            }
        }
        "queue_clear_next" => C::QueueClearNext,
        "remote_save_queue" => C::RemoteSaveQueue {
            name: crate::library::playlists::valid_name(&args!(params, { name: String }))
                .map_err(RpcError::bad_params)?,
        },
        "get_queue_page" => {
            let (offset, limit) = args!(params, { offset: usize, limit: usize });
            C::GetQueuePage {
                offset,
                limit: page_limit(limit as u64)? as usize,
            }
        }
        "queue_jump" => C::QueueJump {
            index: args!(params, { index: usize }),
        },
        "get_remote_state" => C::GetRemoteState,
        "get_sources" => C::GetSources,
        "get_track_summaries" => C::GetTrackSummaries {
            refs: bounded(args!(params, { refs: Vec<TrackRef> }))?,
        },
        "search_source" => {
            let (source, query, limit) =
                args!(params, { source: SourceKey, query: String, limit: u32 });
            C::SearchSource {
                source,
                query: search_query(query)?,
                limit,
            }
        }
        "search_top" => {
            let (query, limit) = args!(params, { query: String, limit: u32 });
            C::SearchTop {
                query: search_query(query)?,
                limit,
            }
        }
        "set_favorite" => {
            let (item, favorite) = args!(params, { item: FavoriteTarget, favorite: bool });
            C::SetFavorite { item, favorite }
        }
        // The key is a `SourceKey`, so it is parsed and bounded like `search_source`'s.
        "get_favorite_refs" => C::GetFavoriteRefs {
            source: args!(params, { source: SourceKey }),
        },
        // The queries are core's own shapes; the bounds are the desktop's
        // (`commands::bounded_*`), but for the phone's smaller pages.
        "library_albums" => {
            let (source, mut query) = args!(params, { source: SourceKey, query: AlbumQuery });
            query.page = phone_page(query.page);
            C::LibraryAlbums {
                source,
                query: commands::bounded_album_query(query).map_err(RpcError::bad_params)?,
            }
        }
        "library_artists" => {
            let (source, mut query) = args!(params, { source: SourceKey, query: ArtistQuery });
            query.page = phone_page(query.page);
            C::LibraryArtists {
                source,
                query: commands::bounded_artist_query(query).map_err(RpcError::bad_params)?,
            }
        }
        "library_tracks" => {
            let (source, mut query) = args!(params, { source: SourceKey, query: TrackQuery });
            query.page = phone_page(query.page);
            C::LibraryTracks {
                source,
                query: commands::bounded_track_query(query).map_err(RpcError::bad_params)?,
            }
        }
        "library_genres" => C::LibraryGenres {
            source: args!(params, { source: SourceKey }),
        },
        "library_folder" => {
            let (source, id, page) =
                args!(params, { source: SourceKey, id: Option<String>, page: Page });
            C::LibraryFolder {
                source,
                id: commands::bounded_folder_id(id).map_err(RpcError::bad_params)?,
                page: phone_page(page),
            }
        }
        "library_album" => C::LibraryAlbum {
            album: args!(params, { album: AlbumRef }),
        },
        "library_artist" => C::LibraryArtist {
            artist: args!(params, { artist: ArtistRef }),
        },
        "local_mixes" => C::LocalMixes,
        "local_mix" => {
            let (id, page, order) = args!(params, {
                id: String, page: Page, order: Option<crate::mixes::MixOrder>
            });
            if id.len() > crate::mixes::MIX_ID_MAX_BYTES {
                return Err(RpcError::bad_params(format!(
                    "mix id must be at most {} bytes",
                    crate::mixes::MIX_ID_MAX_BYTES
                )));
            }
            C::LocalMix {
                id,
                page: phone_page(page),
                order,
            }
        }
        "local_artist_mix" => {
            let (artist_ref, page) = args!(params, { artist_ref: ArtistRef, page: Page });
            C::LocalArtistMix {
                artist_ref,
                page: phone_page(page),
            }
        }
        "local_similar_mix" => {
            let (track_ref, page) = args!(params, { track_ref: TrackRef, page: Page });
            C::LocalSimilarMix {
                track_ref,
                page: phone_page(page),
            }
        }
        "local_sound_mixes" => C::LocalSoundMixes,
        "oxitide_playlists" => C::OxitidePlaylists,
        "oxitide_playlist" => {
            let (id, page) = args!(params, { id: PlaylistRef, page: Page });
            C::OxitidePlaylist {
                id,
                page: phone_page(page),
            }
        }
        // The same guards as `queue_add`: at most `MAX_PLAY_ITEMS` items, and only a
        // trusted cover survives into the stored snapshot.
        "oxitide_playlist_add" => {
            let (id, items, position) =
                args!(params, { id: PlaylistRef, items: Vec<QueueItem>, position: Option<u32> });
            C::OxitidePlaylistAdd {
                id,
                items: trusted_items(items)?,
                position,
            }
        }
        "search" => C::Search {
            query: args!(params, { query: String }),
        },
        "get_home" => C::GetHome,
        "get_explore" => C::GetExplore,
        "get_page" => {
            let path = args!(params, { path: String });
            if !is_page_path(&path) {
                return Err(RpcError::bad_params("not a TIDAL page"));
            }
            C::GetPage { path }
        }
        "get_for_you" => C::GetForYou,
        "get_favorite_mixes" => C::GetFavoriteMixes,
        "get_mix" => C::GetMix {
            id: safe_id(args!(params, { id: String }))?,
        },
        "get_track_radio" => C::GetTrackRadio {
            track_id: args!(params, { track_id: u64 }),
        },
        "get_artist_radio" => C::GetArtistRadio {
            artist_id: args!(params, { artist_id: u64 }),
        },
        "get_similar_artists" => C::GetSimilarArtists {
            artist_id: args!(params, { artist_id: u64 }),
        },
        "get_album" => C::GetAlbum {
            id: args!(params, { id: u64 }),
        },
        "get_album_tracks" => C::GetAlbumTracks {
            id: args!(params, { id: u64 }),
        },
        "get_album_info" => C::GetAlbumInfo {
            id: args!(params, { id: u64 }),
        },
        "get_playlist" => C::GetPlaylist {
            id: safe_id(args!(params, { id: String }))?,
        },
        "get_playlist_tracks_page" => {
            let (id, offset, limit) = args!(params, { id: String, offset: u32, limit: u32 });
            C::GetPlaylistTracksPage {
                id: safe_id(id)?,
                offset,
                limit: page_limit(limit)?,
            }
        }
        "get_artist" => C::GetArtist {
            id: args!(params, { id: u64 }),
        },
        "get_artist_page" => C::GetArtistPage {
            artist_id: args!(params, { artist_id: u64 }),
        },
        "get_artist_top_tracks_page" => {
            let (artist_id, limit, offset) =
                args!(params, { artist_id: u64, limit: u32, offset: u32 });
            C::GetArtistTopTracksPage {
                artist_id,
                limit: page_limit(limit)?,
                offset,
            }
        }
        "get_artist_albums_all" => {
            let (artist_id, filter) = args!(params, { artist_id: u64, filter: ArtistDiscography });
            C::GetArtistAlbumsAll { artist_id, filter }
        }
        "get_track" => C::GetTrack {
            id: args!(params, { id: u64 }),
        },
        "get_lyrics" => {
            let (track_id, title, artist, album, duration_secs) = args!(params, {
                track_id: TrackRef, title: String, artist: String, album: Option<String>, duration_secs: u64,
            });
            C::GetLyrics {
                track_id,
                title,
                artist,
                album,
                duration_secs,
            }
        }
        "analyze_cover" => {
            let (uuid, theme) = args!(params, { uuid: ArtRef, theme: crate::palette::Room });
            if crate::media_controls::cover_url(&uuid, 160).is_none() {
                return Err(RpcError::bad_params("not a cover id"));
            }
            C::AnalyzeCover { uuid, theme }
        }
        "get_favorite_tracks_page" => {
            let (offset, limit) = args!(params, { offset: u32, limit: u32 });
            C::GetFavoriteTracksPage {
                offset,
                limit: page_limit(limit)?,
            }
        }
        "get_favorite_albums" => C::GetFavoriteAlbums,
        "get_favorite_artists" => C::GetFavoriteArtists,
        "get_favorite_ids" => C::GetFavoriteIds,
        "get_user_playlists" => C::GetUserPlaylists,
        "get_collection_items" => {
            let (folder_id, order) =
                args!(params, { folder_id: Option<String>, order: Option<String> });
            C::GetCollectionItems {
                folder_id: folder_id.map(safe_id).transpose()?,
                order,
            }
        }
        "get_history_page" => {
            let (offset, limit) = args!(params, { offset: usize, limit: usize });
            C::GetHistoryPage {
                offset,
                limit: page_limit(limit as u64)? as usize,
            }
        }
        "set_favorite_track" => {
            let (track_id, favorite) = args!(params, { track_id: u64, favorite: bool });
            C::SetFavoriteTrack { track_id, favorite }
        }
        "set_favorite_album" => {
            let (album_id, favorite) = args!(params, { album_id: u64, favorite: bool });
            C::SetFavoriteAlbum { album_id, favorite }
        }
        "set_favorite_artist" => {
            let (artist_id, favorite) = args!(params, { artist_id: u64, favorite: bool });
            C::SetFavoriteArtist {
                artist_id,
                favorite,
            }
        }
        "add_playlist_tracks" => {
            let (id, track_ids, allow_duplicates) =
                args!(params, { id: String, track_ids: Vec<u64>, allow_duplicates: bool });
            C::AddPlaylistTracks {
                id: safe_id(id)?,
                track_ids: bounded(track_ids)?,
                allow_duplicates,
            }
        }
        "remote_cast_devices" => C::RemoteCastDevices,
        "remote_cast_to" => {
            let device_id = args!(params, { device_id: String });
            if device_id.is_empty() || device_id.len() > MAX_DEVICE_ID_BYTES {
                return Err(RpcError::bad_params("not a device id"));
            }
            C::RemoteCastTo { device_id }
        }
        "remote_stop_cast" => C::RemoteStopCast,
        "remote_outputs" => C::RemoteOutputs,
        // `""` is the system default; the id is checked against the list the phone gets.
        "remote_set_output" => {
            let (id, full_volume) = args!(params, { id: String, full_volume: Option<bool> });
            if id.len() > MAX_OUTPUT_ID_BYTES {
                return Err(RpcError::bad_params("not an output id"));
            }
            C::RemoteSetOutput {
                id,
                full_volume: full_volume.unwrap_or(false),
            }
        }
        _ => return Err(RpcError::new("unknown_method", method.to_string())),
    })
}

fn json<T: Serialize>(result: Result<T, String>) -> Result<Value, String> {
    result.and_then(|value| serde_json::to_value(value).map_err(|e| e.to_string()))
}

/// Run a command against the desktop app. `GetRemoteState` and
/// `GetQueuePage` are answered by the event hub and never reach here.
pub async fn execute<R: Runtime>(
    app: &AppHandle<R>,
    command: RemoteCommand,
) -> Result<Value, String> {
    use RemoteCommand as C;
    let state = app.state::<AppState>();
    match command {
        C::PlayPause => json(commands::play_pause(state)),
        C::Next => json(commands::next(state)),
        C::Prev => json(commands::prev(state)),
        C::Seek { position_ms } => json(commands::seek(state, position_ms)),
        // The phone's volume is live only; it never rewrites config.toml.
        C::SetVolume { volume } => json(commands::set_volume(state, volume, false)),
        C::SetShuffle { enabled } => json(commands::set_shuffle(state, enabled)),
        C::SetRepeat { mode } => json(commands::set_repeat(state, mode)),
        C::FadeAndPause { duration_ms } => json(commands::fade_and_pause(state, duration_ms)),
        C::Retry => json(commands::retry(state)),
        C::SetSleepTimer { request } => json(sleep_timer::set(&state, request)),
        C::PlayTrackIds {
            ids,
            start,
            shuffle,
        } => json(commands::play_track_ids(state, ids, start, shuffle).await),
        C::PlayPageItems {
            items,
            start,
            shuffle,
        } => json(commands::play_page_items(state, items, start, shuffle).await),
        C::PlayTracks {
            items,
            start,
            shuffle,
        } => json(commands::play_tracks(state, items, start, shuffle, None)),
        C::QueueAdd { items } => json(commands::queue_add(state, items)),
        C::QueuePlayNext { items } => json(commands::queue_play_next(state, items)),
        C::QueueRemove { index } => json(commands::queue_remove(state, index)),
        C::QueueReorder { from, to } => json(commands::queue_reorder(state, from, to)),
        C::QueueClear => json(commands::queue_clear(state)),
        C::QueueInsert { index, items } => json(commands::queue_insert(state, index, items)),
        C::QueueClearNext => {
            let player = state.player().ok_or_else(|| "not logged in".to_string())?;
            json(
                player
                    .engine
                    .handle(EngineCmd::ClearNext)
                    .map_err(|error| error.to_string()),
            )
        }
        C::RemoteSaveQueue { name } => {
            // The rows come from the engine, so the phone never sends them.
            let player = state.player().ok_or_else(|| "not logged in".to_string())?;
            let queue = player.engine.state().queue;
            if queue.is_empty() {
                return Err("the queue is empty".to_string());
            }
            let items = queue.to_vec();
            json(commands::oxitide_playlist_create(state, name, String::new(), Some(items)).await)
        }
        C::QueueJump { index } => {
            // The desktop rail's jump (`play_tracks(queue, index)`), with the
            // queue taken from the engine so the phone never uploads items.
            let player = state.player().ok_or_else(|| "not logged in".to_string())?;
            let queue = player.engine.state().queue;
            if index >= queue.len() {
                return Err("queue index out of range".to_string());
            }
            let items =
                std::sync::Arc::try_unwrap(queue).unwrap_or_else(|shared| (*shared).clone());
            json(commands::play_tracks(state, items, index, None, Some(true)))
        }
        C::GetQueuePage { .. } | C::GetRemoteState => Err("answered by the event hub".to_string()),
        C::GetSources => {
            serde_json::to_value(commands::get_sources(state)).map_err(|error| error.to_string())
        }
        C::GetTrackSummaries { refs } => json(commands::get_track_summaries(state, refs).await),
        C::SearchSource {
            source,
            query,
            limit,
        } => json(commands::search_source(state, source, query, limit).await),
        C::SearchTop { query, limit } => json(commands::search_top(state, query, limit).await),
        C::SetFavorite { item, favorite } => {
            json(commands::set_favorite(state, item, favorite).await)
        }
        C::GetFavoriteRefs { source } => json(commands::get_favorite_refs(state, source).await),
        C::LibraryAlbums { source, query } => {
            json(commands::library_albums(state, source, query).await)
        }
        C::LibraryArtists { source, query } => {
            json(commands::library_artists(state, source, query).await)
        }
        C::LibraryTracks { source, query } => {
            json(commands::library_tracks(state, source, query).await)
        }
        C::LibraryGenres { source } => json(commands::library_genres(state, source, None).await),
        C::LibraryFolder { source, id, page } => {
            json(commands::library_folder(state, source, id, page).await)
        }
        C::LibraryAlbum { album } => json(commands::library_album(state, album).await),
        C::LibraryArtist { artist } => json(commands::library_artist(state, artist).await),
        C::LocalMixes => json(commands::local_mixes(state).await),
        C::LocalMix { id, page, order } => json(commands::local_mix(state, id, page, order).await),
        C::LocalArtistMix { artist_ref, page } => {
            json(commands::local_artist_mix(state, artist_ref, page).await)
        }
        C::LocalSimilarMix { track_ref, page } => {
            json(commands::local_similar_mix(state, track_ref, page).await)
        }
        C::LocalSoundMixes => json(commands::local_sound_mixes(state).await),
        C::OxitidePlaylists => json(commands::oxitide_playlists(state).await),
        C::OxitidePlaylist { id, page } => json(commands::oxitide_playlist(state, id, page).await),
        C::OxitidePlaylistAdd {
            id,
            items,
            position,
        } => json(commands::oxitide_playlist_add(state, id, items, position).await),
        C::Search { query } => json(commands::search(state, query).await),
        C::GetHome => json(commands::get_home(state).await),
        C::GetExplore => json(commands::get_explore(state).await),
        C::GetPage { path } => json(commands::get_page(state, path).await),
        C::GetForYou => json(commands::get_for_you(state).await),
        C::GetFavoriteMixes => json(commands::get_favorite_mixes(state).await),
        C::GetMix { id } => json(commands::get_mix(state, id).await),
        C::GetTrackRadio { track_id } => json(commands::get_track_radio(state, track_id).await),
        C::GetArtistRadio { artist_id } => json(commands::get_artist_radio(state, artist_id).await),
        C::GetSimilarArtists { artist_id } => {
            json(commands::get_similar_artists(state, artist_id).await)
        }
        C::GetAlbum { id } => json(commands::get_album(state, id).await),
        C::GetAlbumTracks { id } => json(commands::get_album_tracks(state, id).await),
        C::GetAlbumInfo { id } => json(commands::get_album_info(state, id).await),
        C::GetPlaylist { id } => json(commands::get_playlist(state, id).await),
        C::GetPlaylistTracksPage { id, offset, limit } => {
            json(commands::get_playlist_tracks_page(state, id, offset, limit).await)
        }
        C::GetArtist { id } => json(commands::get_artist(state, id).await),
        C::GetArtistPage { artist_id } => json(commands::get_artist_page(state, artist_id).await),
        C::GetArtistTopTracksPage {
            artist_id,
            limit,
            offset,
        } => json(commands::get_artist_top_tracks_page(state, artist_id, limit, offset).await),
        C::GetArtistAlbumsAll { artist_id, filter } => {
            json(commands::get_artist_albums_all(state, artist_id, filter).await)
        }
        C::GetTrack { id } => json(commands::get_track(state, id).await),
        C::GetLyrics {
            track_id,
            title,
            artist,
            album,
            duration_secs,
        } => json(commands::get_lyrics(state, track_id, title, artist, album, duration_secs).await),
        C::AnalyzeCover { uuid, theme } => json(commands::analyze_cover(state, uuid, theme).await),
        C::GetFavoriteTracksPage { offset, limit } => {
            json(commands::get_favorite_tracks_page(state, offset, limit).await)
        }
        C::GetFavoriteAlbums => json(commands::get_favorite_albums(state).await),
        C::GetFavoriteArtists => json(commands::get_favorite_artists(state).await),
        C::GetFavoriteIds => json(commands::get_favorite_ids(state).await),
        C::GetUserPlaylists => json(commands::get_user_playlists(state).await),
        C::GetCollectionItems { folder_id, order } => {
            json(commands::get_collection_items(state, folder_id, order).await)
        }
        C::GetHistoryPage { offset, limit } => {
            json(commands::get_history_page(state, offset, limit))
        }
        C::SetFavoriteTrack { track_id, favorite } => {
            json(commands::set_favorite_track(state, track_id, favorite).await)
        }
        C::SetFavoriteAlbum { album_id, favorite } => {
            json(commands::set_favorite_album(state, album_id, favorite).await)
        }
        C::SetFavoriteArtist {
            artist_id,
            favorite,
        } => json(commands::set_favorite_artist(state, artist_id, favorite).await),
        C::AddPlaylistTracks {
            id,
            track_ids,
            allow_duplicates,
        } => json(commands::add_playlist_tracks(state, id, track_ids, allow_duplicates).await),
        // TC-D12: the controller checks the known list and the setting itself.
        C::RemoteCastDevices => {
            let show_devices = state.config().connect.show_devices;
            json(Ok(state.cast.controller.remote_devices(show_devices).await))
        }
        C::RemoteCastTo { device_id } => json(
            state
                .cast
                .controller
                .remote_cast_to(crate::cast::app::context(&state), device_id)
                .await,
        ),
        C::RemoteStopCast => {
            state
                .cast
                .controller
                .stop(false, crate::cast::log::StopReason::Phone);
            json(Ok(()))
        }
        C::RemoteOutputs => json(outputs::list(app).await),
        C::RemoteSetOutput { id, full_volume } => json(outputs::pick(app, id, full_volume).await),
    }
}

#[cfg(test)]
mod tests {
    use oxitide_core::{AlbumSort, SortDirection};

    use super::*;
    use serde_json::json;

    /// Allowlisted methods with no `#[tauri::command]` of the same name.
    const REMOTE_ONLY: &[&str] = &[
        "get_queue_page",
        "queue_jump",
        "get_remote_state",
        // TIDAL Connect (TC-D12): the phone's own casts; the desktop's are `cast_to` and
        // `stop_cast`.
        "remote_cast_devices",
        "remote_cast_to",
        "remote_stop_cast",
        // The desktop's are `get_output_devices` and `set_output_device` (RM2-D27).
        "remote_outputs",
        "remote_set_output",
        // RM2-D29.
        "queue_clear_next",
        "remote_save_queue",
    ];

    /// Desktop commands deliberately unreachable from a phone (spec §6.3).
    /// A new `generate_handler!` entry must be added here or to `ALLOWLIST`,
    /// so exposure is always a reviewed change.
    const NOT_EXPOSED: &[&str] = &[
        "auth_begin",
        "auth_complete",
        "auth_take_result",
        "auth_restore",
        "auth_status",
        "auth_logout",
        "get_keyring_status",
        "get_track_credits",
        "get_playlist_tracks",
        "get_feed",
        // Desktop Home's Rewind link and listening-history row; the phone's
        // Home has neither.
        "get_home_extras",
        "get_history_mixes",
        "get_artist_profile",
        // The own profile and its editor are desktop only; the phone's artist
        // page has no public-playlists shelf.
        "get_my_profile",
        "get_user_public_playlists",
        "get_editable_profile",
        "update_my_profile",
        "upload_my_profile_art",
        "remove_my_profile_art",
        "get_artist_top_tracks",
        "get_artist_albums",
        // Desktop Explore's per-type paging; the phone's search uses `search`.
        "search_type",
        // The second half of a desktop play started from loaded rows (a
        // search play's later artist tracks, the rest of Tracks); the
        // phone's plays send whole lists.
        "queue_extend_context",
        // A desktop setting; the phone has no settings page.
        "set_autoplay",
        // Save for Later and playlist collaboration have no phone UI.
        "get_save_for_later_ids",
        "get_save_for_later_page",
        "set_save_for_later",
        "playlist_invite",
        "playlist_members",
        "open_external",
        "get_custom_titlebar",
        "set_snap_target",
        "get_scrobble_status",
        "lastfm_begin_auth",
        "lastfm_complete_auth",
        "lastfm_cancel_auth",
        "lastfm_disconnect",
        "listenbrainz_connect",
        "listenbrainz_disconnect",
        "set_scrobble_enabled",
        "create_folder",
        "rename_folder",
        "remove_collection_entry",
        "move_playlists_to_folder",
        "get_purchases",
        "get_favorite_tracks",
        "create_playlist",
        "set_playlist_public",
        "rename_playlist",
        "delete_playlist",
        "remove_playlist_items",
        "restore_playlist_items",
        "move_playlist_items",
        "get_stats",
        "get_artist_top_plays",
        "clear_history",
        "set_history_enabled",
        "set_history_max_entries",
        "get_track_flags",
        "get_play_counts",
        "get_album_release_dates",
        "set_block_explicit",
        "set_block_ai",
        "set_show_labels",
        "apply_content_filters",
        "get_playback_state",
        "get_restored_session",
        "restore_session",
        "set_play_source",
        "clear_session",
        "get_config",
        // The whole picker, with its settings and hidden devices; the phone's are
        // `remote_outputs` and `remote_set_output`.
        "get_output_devices",
        "set_output_device",
        "set_device_mode",
        "set_device_prefs",
        "set_device_icons",
        "move_device_prefs",
        "set_preferred_quality",
        "set_exclusive_fallback",
        "set_exclusive_volume_warning",
        "set_dsp_settings",
        // AutoMix replay lab: desktop A/B tool returning WAV bytes.
        "automix_render",
        "get_audio_status",
        "get_cache_status",
        "clear_cache",
        "set_allow_fallback",
        "set_quality_display",
        "set_search_scope",
        "set_shortcut",
        "reset_shortcuts",
        "tidal_known_formats",
        "set_ui_mode",
        "set_theme",
        "set_instrument_tone",
        "set_typeface",
        "set_custom_typeface",
        "set_density",
        "set_cover_shape",
        "set_dynamic_color",
        "set_rack_settings",
        "set_level_meter",
        "set_queue_width",
        "set_mini_mode",
        "set_start_in_mini",
        "set_oneko",
        "set_catjam",
        "set_catjam_coat",
        "set_catjam_scale",
        // Desktop language; the phone follows its own browser's language.
        "set_language",
        "set_shell_language",
        // Desktop interface zoom; the phone has its own browser zoom.
        "set_zoom",
        "set_beat_tracking",
        "set_position_feed_live",
        // The phone's state carries it.
        "get_sleep_timer",
        "set_hover_panels",
        "set_row_separators",
        "set_sidebar_record_size",
        "set_sidebar_record_fade",
        "set_player_bar_style",
        "set_queue_style",
        "set_smtc",
        "set_discord",
        "set_close_to_tray",
        "set_hotkey",
        "set_hotkey_capture",
        "get_hotkey_status",
        "set_up_portal_hotkeys",
        "change_portal_hotkeys",
        "set_cache_max_size_mb",
        "set_cache_clear_on_exit",
        // Desktop storage settings and the startup config notice.
        "set_cache_dir",
        "pick_cache_dir",
        "get_config_problem",
        "open_config_folder",
        "get_logs_dir",
        "open_logs_folder",
        // The desktop pages' render-failure report; the phone has its own UI.
        "log_page_error",
        // The preview's field log is the desktop's own record.
        "field_log_status",
        "field_ui_events",
        "field_marker_begin",
        "field_marker_note",
        "get_diagnostics",
        "perf_mark",
        "perf_quit",
        "perf_close_window",
        "get_perf_snapshot",
        "perf_submit_ui_metrics",
        "perf_queue_build",
        "perf_cast_status",
        "perf_add_library",
        "get_remote_status",
        "set_remote_enabled",
        "set_remote_settings",
        "begin_remote_pairing",
        "cancel_remote_pairing",
        "list_remote_devices",
        "revoke_remote_device",
        "resolve_remote_pair_request",
        "rename_remote_device",
        "get_update_support",
        "check_for_update",
        "download_update",
        "cancel_update_download",
        "install_update",
        "get_update_status",
        "skip_update",
        "get_whats_new",
        "mark_notes_seen",
        "take_update_resume",
        "set_update_check_on_start",
        // Source settings change what the whole app runs; desktop only.
        "set_source_enabled",
        "set_source_order",
        "set_default_source",
        // Library folders, rescans and index removals (V2-D26): desktop only.
        "local_add_folder",
        "local_roots",
        "local_remove_root",
        "local_rescan",
        "local_forget_missing",
        // The start gate decides what the desktop window shows (V2-D2): desktop only.
        "get_app_gate",
        // Which TIDAL sign-in the desktop window offers (V2-D4): desktop only.
        "auth_deep_link_available",
        // Onboarding is the desktop window's first run (V2-D37): desktop only.
        "finish_onboarding",
        // Library notices, backups and restore (V2-D31): desktop only.
        "get_notices",
        "library_dismiss_warning",
        "library_backups",
        "library_backup_now",
        "library_backup_folder",
        "library_backup_delete_plan",
        "library_backup_delete",
        "library_restore_plan",
        "library_restore_parts",
        "library_restore",
        "earlier_data",
        "earlier_data_folder",
        "earlier_data_delete",
        // Removing a source and Local's folder art preference (V2-D30, V2-D38): desktop only.
        "local_prefer_folder_art",
        "remove_source",
        // Looking up Local pictures on TIDAL and MusicBrainz (V2-D44): what this computer
        // sends to a service is the desktop's choice.
        "local_fetch_artist_pictures",
        "local_fetch_missing_covers",
        // The Local analysis (V2-D28): its settings change this computer's background
        // work, and its progress line is a Settings detail: desktop only.
        "local_analysis_status",
        "local_analysis",
        "local_analysis_pause_while_playing",
        "local_analysis_tracks_at_once",
        // Marking a drive to be read beside playback is a setting of this computer's
        // drives and background work: desktop only.
        "local_read_beside_playback",
        // The mixes' day start hour decides when this computer's mixes reshuffle, a
        // setting: desktop only.
        "local_mixes_day_start",
        // This computer's 12- or 24-hour clock: a phone shows its own.
        "system_clock",
        // The release build's first-run notice (M7-D7) names a folder on this
        // computer, and dismissing it writes `migration.json`: desktop only.
        "get_migration_notice",
        "dismiss_migration_notice",
        // A local track's file and its reveal in the file manager (V2-D41): desktop only.
        "local_track_file",
        "local_show_in_folder",
        // The tag editor: it reads and rewrites files on this computer (V2-D39): desktop only.
        "local_tags_read",
        "local_tags_pick_cover",
        "local_tags_write",
        "local_tags_restore",
        // Tag health reads the whole Local library's tags and keeps the user's ignores
        // (V2-D40): desktop only.
        "local_tag_health",
        "local_tags_indexed",
        "local_tag_health_ignore",
        "local_tag_health_unignore",
        // OxiTide playlist writes (V2-D21, V2-D26): desktop only. TIDAL's only allowlisted
        // playlist write is `add_playlist_tracks`, whose OxiTide match is allowlisted.
        "oxitide_playlist_create",
        "oxitide_playlist_update",
        "oxitide_playlist_delete",
        "oxitide_playlist_remove",
        "oxitide_playlist_move",
        // Recently deleted (BK-D18): desktop only.
        "oxitide_playlists_deleted",
        "oxitide_playlist_undelete",
        "oxitide_playlist_delete_for_good",
        // M3U8 files are read and written on this computer, chosen in its own dialogs
        // (V2-D22): desktop only.
        "oxitide_playlist_export",
        "oxitide_playlist_import",
        // TIDAL Connect (M6b, TC-D12): the settings, the known-device list, the cast
        // report and discovery stay on the desktop. The phone casts through its own
        // `remote_cast_*` (allowlisted, remote-only): known devices only.
        "get_connect_settings",
        "set_connect_settings",
        "get_known_cast_devices",
        "forget_cast_device",
        "get_cast_report",
        "get_cast_devices",
        "stop_cast_discovery",
        // The desktop's cast (any device found on the LAN), its status, the reattach
        // banner and the quit dialog (TC-D3, TC-D11).
        "cast_to",
        "stop_cast",
        "get_cast_status",
        "cast_reattach",
        "answer_cast_quit",
        // 1.x's going-back gate (1.2.1) runs before the app, never with a remote
        // (and never at all on 2.x: `main()` does not call it).
        "get_going_back",
        "going_back_apply",
        "going_back_quit",
    ];

    /// The command names inside `generate_handler![...]` in `main.rs` and in
    /// the going-back gate app (`going_back.rs`).
    fn handler_commands() -> Vec<String> {
        [include_str!("../main.rs"), include_str!("../going_back.rs")]
            .into_iter()
            .flat_map(|source| {
                let start = source
                    .find("generate_handler![")
                    .expect("generate_handler! in the source");
                let body = &source[start..];
                let end = body.find(']').unwrap();
                body[..end]
                    .split(',')
                    .filter_map(|entry| entry.trim().strip_prefix("commands::"))
                    .map(|name| name.trim().to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Valid params for every allowlisted method.
    fn sample_params(method: &str) -> Value {
        match method {
            "seek" => json!({"positionMs": 1000}),
            "set_volume" => json!({"volume": 0.5}),
            "set_shuffle" => json!({"enabled": true}),
            "set_repeat" => json!({"mode": "all"}),
            "fade_and_pause" => json!({"durationMs": 3000}),
            "play_track_ids" => json!({"ids": [1, 2], "start": 0}),
            "play_page_items" => json!({"items": [{"id": 1}], "start": 0, "shuffle": true}),
            "queue_add" | "queue_play_next" => json!({"items": [{"track_id": 1, "title": "T"}]}),
            "play_tracks" => json!({"items": [{"track_id": 1, "title": "T"}], "start": 0}),
            "queue_remove" | "queue_jump" => json!({"index": 2}),
            "queue_reorder" => json!({"from": 1, "to": 3}),
            "queue_insert" => json!({"index": 2, "items": [{"track_id": 1, "title": "T"}]}),
            "remote_save_queue" => json!({"name": "Friday"}),
            "set_sleep_timer" => json!({"minutes": 30}),
            "remote_set_output" => json!({"id": ""}),
            "get_queue_page" | "get_history_page" | "get_favorite_tracks_page" => {
                json!({"offset": 0, "limit": 50})
            }
            "search" => json!({"query": "x"}),
            "get_page" => json!({"path": "pages/genre_hip_hop"}),
            "get_mix" | "get_playlist" => json!({"id": "abc"}),
            "get_track_radio" => json!({"trackId": 1}),
            "get_artist_radio" | "get_similar_artists" | "get_artist_page" => {
                json!({"artistId": 1})
            }
            "get_album" | "get_album_tracks" | "get_album_info" | "get_track" | "get_artist" => {
                json!({"id": 7})
            }
            "get_playlist_tracks_page" => json!({"id": "abc", "offset": 0, "limit": 100}),
            "get_artist_top_tracks_page" => json!({"artistId": 1, "limit": 20, "offset": 0}),
            "get_artist_albums_all" => json!({"artistId": 1, "filter": "eps_and_singles"}),
            "get_lyrics" => json!({
                "trackId": 1, "title": "T", "artist": "A", "album": null, "durationSecs": 200
            }),
            "get_collection_items" => json!({"folderId": "root"}),
            "analyze_cover" => {
                json!({"uuid": "660f113b-e63f-4c2b-a021-33350ca6948b", "theme": "dark"})
            }
            "set_favorite_track" => json!({"trackId": 1, "favorite": true}),
            "set_favorite_album" => json!({"albumId": 1, "favorite": false}),
            "set_favorite_artist" => json!({"artistId": 1, "favorite": true}),
            "get_track_summaries" => json!({"refs": ["tidal:1", "tidal:2"]}),
            "search_source" => json!({"source": "tidal", "query": "x", "limit": 10}),
            "search_top" => json!({"query": "x", "limit": 10}),
            "set_favorite" => {
                json!({"item": {"kind": "track", "ref": "tidal:1"}, "favorite": true})
            }
            "get_favorite_refs" => json!({"source": "local"}),
            "library_albums" => json!({"source": "local", "query": {
                "sort": "title", "direction": "ascending",
                "page": {"offset": 0, "limit": 50}
            }}),
            "library_artists" => json!({"source": "local", "query": {
                "include_track_artists": false, "page": {"offset": 0, "limit": 50}
            }}),
            "library_tracks" => json!({"source": "local", "query": {
                "sort": "title", "direction": "ascending",
                "page": {"offset": 0, "limit": 50}
            }}),
            "library_genres" => json!({"source": "local"}),
            "library_folder" => json!({
                "source": "local", "id": null, "page": {"offset": 0, "limit": 50}
            }),
            "library_album" => json!({"album": "local:1"}),
            "library_artist" => json!({"artist": "local:1"}),
            "local_mix" => json!({"id": "genre:rock", "page": {"offset": 0, "limit": 50}}),
            "local_artist_mix" => json!({
                "artistRef": "local:1", "page": {"offset": 0, "limit": 50}
            }),
            "local_similar_mix" => json!({
                "trackRef": "local:1", "page": {"offset": 0, "limit": 50}
            }),
            "oxitide_playlist" => json!({
                "id": "oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90",
                "page": {"offset": 0, "limit": 50}
            }),
            "oxitide_playlist_add" => json!({
                "id": "oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90",
                "items": [{"track_id": "tidal:1", "title": "T"}],
                "position": 0
            }),
            "add_playlist_tracks" => {
                json!({"id": "abc", "trackIds": [1], "allowDuplicates": false})
            }
            "remote_cast_to" => json!({"deviceId": "fake-device-0001"}),
            _ => Value::Null,
        }
    }

    #[test]
    fn every_allowlisted_method_parses() {
        for method in ALLOWLIST {
            let parsed = parse(method, sample_params(method));
            assert!(parsed.is_ok(), "{method}: {:?}", parsed.err());
        }
    }

    /// TC-D12: the phone words a cast failure by its code; any other command's error, or a
    /// code it does not know, is `failed`.
    #[test]
    fn a_failure_keeps_only_the_codes_of_its_command() {
        let codes = |method: &str| parse(method, sample_params(method)).unwrap().error_codes();
        let cast = codes("remote_cast_to");
        let error = command_error(cast, "forbidden: not a device this PC has cast to".into());
        assert_eq!(error.code, "forbidden");
        assert_eq!(error.message, "not a device this PC has cast to");
        assert_eq!(
            command_error(cast, "nothing_to_cast: x".into()).code,
            "nothing_to_cast"
        );
        assert_eq!(command_error(cast, "load_failed: x".into()).code, "failed");
        assert_eq!(command_error(cast, "no code here".into()).code, "failed");
        let output = codes("remote_set_output");
        for code in ["forbidden", "louder"] {
            assert_eq!(command_error(output, format!("{code}: x")).code, code);
        }
        assert_eq!(
            command_error(output, "already_casting: x".into()).code,
            "failed"
        );
        let other = command_error(codes("next"), "forbidden: x".into());
        assert_eq!(other.code, "failed", "any other command");
        assert_eq!(other.message, "forbidden: x");
        assert!(parse("remote_cast_to", json!({"deviceId": ""})).is_err());
        assert!(parse("remote_cast_to", json!({"deviceId": "x".repeat(300)})).is_err());
        assert!(parse("remote_cast_to", json!({})).is_err());
        assert!(matches!(
            parse("remote_cast_to", json!({"deviceId": "fake"})).unwrap(),
            RemoteCommand::RemoteCastTo { device_id } if device_id == "fake"
        ));
        assert_eq!(codes("remote_stop_cast"), cast);
    }

    /// RM2-D27: an id is only bounded here; `outputs::check` holds it against the list.
    #[test]
    fn an_output_pick_asks_unless_it_says_full_volume() {
        let pick = |params: Value| match parse("remote_set_output", params).unwrap() {
            RemoteCommand::RemoteSetOutput { id, full_volume } => (id, full_volume),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(pick(json!({"id": ""})), (String::new(), false));
        assert_eq!(
            pick(json!({"id": "asio:Focusrite", "fullVolume": true})),
            ("asio:Focusrite".to_string(), true)
        );
        for bad in [
            json!({}),
            json!({"id": 5}),
            json!({"id": "x".repeat(MAX_OUTPUT_ID_BYTES + 1)}),
        ] {
            assert_eq!(
                parse("remote_set_output", bad).unwrap_err().code,
                "bad_params"
            );
        }
    }

    #[test]
    fn a_phone_sets_the_sleep_timer_within_its_bounds() {
        let set = |params: Value| match parse("set_sleep_timer", params) {
            Ok(RemoteCommand::SetSleepTimer { request }) => Ok(request),
            Ok(other) => panic!("unexpected {other:?}"),
            Err(error) => Err(error.code),
        };
        assert_eq!(set(json!({"minutes": 45})), Ok(SleepRequest::Minutes(45)));
        assert_eq!(
            set(json!({"endOfTrack": true})),
            Ok(SleepRequest::EndOfTrack)
        );
        assert_eq!(set(Value::Null), Ok(SleepRequest::Off));
        for bad in [
            json!({"minutes": 0}),
            json!({"minutes": 100_000}),
            json!({"minutes": -5}),
            json!({"minutes": 15, "endOfTrack": true}),
        ] {
            assert_eq!(set(bad.clone()), Err("bad_params"), "{bad}");
        }
    }

    /// RM2-D29: *Undo* sends a row back whole, with the guards of any other item.
    #[test]
    fn a_removed_row_comes_back_with_its_links_and_only_a_trusted_cover() {
        let params = json!({"index": 3, "items": [{
            "track_id": "tidal:1", "title": "T", "album_id": "tidal:7",
            "artist_refs": [{"id": "tidal:9", "name": "A"}],
            "cover": "https://evil.example/x.jpg"
        }]});
        match parse("queue_insert", params).unwrap() {
            RemoteCommand::QueueInsert { index, items } => {
                assert_eq!(index, 3);
                assert_eq!(items[0].album_id, Some(AlbumRef::tidal(7)));
                assert_eq!(items[0].artist_refs.len(), 1);
                assert!(items[0].cover.is_none());
            }
            other => panic!("unexpected {other:?}"),
        }
        let many: Vec<Value> = (0..=MAX_PLAY_ITEMS)
            .map(|_| json!({"track_id": "tidal:1", "title": "T"}))
            .collect();
        assert_eq!(
            parse("queue_insert", json!({"index": 0, "items": many}))
                .unwrap_err()
                .code,
            "bad_params"
        );
    }

    #[test]
    fn a_saved_queue_needs_a_name() {
        match parse("remote_save_queue", json!({"name": "  Friday  "})).unwrap() {
            RemoteCommand::RemoteSaveQueue { name } => assert_eq!(name, "Friday"),
            other => panic!("unexpected {other:?}"),
        }
        for name in [String::new(), "   ".into(), "x".repeat(201)] {
            assert_eq!(
                parse("remote_save_queue", json!({"name": name}))
                    .unwrap_err()
                    .code,
                "bad_params"
            );
        }
    }

    #[test]
    fn unknown_and_excluded_methods_are_denied() {
        for method in NOT_EXPOSED.iter().chain(["", "eval", "PLAY_PAUSE"].iter()) {
            let err = parse(method, json!({})).unwrap_err();
            assert_eq!(err.code, "unknown_method", "{method}");
        }
    }

    #[test]
    fn every_registered_command_is_classified() {
        let handlers = handler_commands();
        assert!(handlers.len() > 100, "parsed {} commands", handlers.len());
        for name in &handlers {
            let allowed = ALLOWLIST.contains(&name.as_str());
            let excluded = NOT_EXPOSED.contains(&name.as_str());
            assert!(
                allowed ^ excluded,
                "`{name}` must be in exactly one of ALLOWLIST / NOT_EXPOSED (new commands default to denied)"
            );
        }
        for name in ALLOWLIST.iter().filter(|m| !REMOTE_ONLY.contains(m)) {
            assert!(
                handlers.iter().any(|h| h == name),
                "`{name}` is not a registered command"
            );
        }
        for name in REMOTE_ONLY {
            assert!(
                !handlers.iter().any(|h| h == name),
                "`{name}` must stay remote-only"
            );
        }
    }

    #[test]
    fn params_map_from_camel_case() {
        match parse("get_lyrics", sample_params("get_lyrics")).unwrap() {
            RemoteCommand::GetLyrics {
                track_id,
                duration_secs,
                album,
                ..
            } => {
                assert_eq!(
                    (track_id, duration_secs, album),
                    (TrackRef::tidal(1), 200, None)
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let err = parse("seek", json!({"position_ms": 5})).unwrap_err();
        assert_eq!(
            err.code, "bad_params",
            "snake_case params are not the wire format"
        );
        assert_eq!(parse("seek", Value::Null).unwrap_err().code, "bad_params");
    }

    #[test]
    fn limits_are_capped() {
        for method in [
            "get_queue_page",
            "get_history_page",
            "get_favorite_tracks_page",
        ] {
            assert!(parse(method, json!({"offset": 0, "limit": 200})).is_ok());
            let err = parse(method, json!({"offset": 0, "limit": 201})).unwrap_err();
            assert_eq!(err.code, "bad_params", "{method}");
        }
        let ids: Vec<u64> = (0..5001).collect();
        let err = parse("play_track_ids", json!({"ids": ids, "start": 0})).unwrap_err();
        assert_eq!(err.code, "bad_params");
        let ids: Vec<u64> = (0..5000).collect();
        assert!(parse("play_track_ids", json!({"ids": ids, "start": 0})).is_ok());
    }

    #[test]
    fn generic_search_params_are_bounded() {
        let longest = "x".repeat(MAX_SEARCH_QUERY_CHARS);
        assert!(parse(
            "search_source",
            json!({"source": "tidal", "query": longest, "limit": 10})
        )
        .is_ok());
        let too_long = "x".repeat(MAX_SEARCH_QUERY_CHARS + 1);
        for (method, params) in [
            (
                "search_source",
                json!({"source": "tidal", "query": too_long, "limit": 10}),
            ),
            ("search_top", json!({"query": too_long, "limit": 10})),
        ] {
            assert_eq!(
                parse(method, params).unwrap_err().code,
                "bad_params",
                "{method}"
            );
        }

        let refs: Vec<TrackRef> = (0..=MAX_PLAY_ITEMS as u64).map(TrackRef::tidal).collect();
        assert_eq!(
            parse("get_track_summaries", json!({"refs": refs}))
                .unwrap_err()
                .code,
            "bad_params"
        );
        let refs: Vec<TrackRef> = (0..MAX_PLAY_ITEMS as u64).map(TrackRef::tidal).collect();
        assert!(parse("get_track_summaries", json!({"refs": refs})).is_ok());

        let bad_source = parse(
            "search_source",
            json!({"source": "Tidal", "query": "x", "limit": 10}),
        )
        .unwrap_err();
        assert_eq!(bad_source.code, "bad_params");
    }

    #[test]
    fn set_favorite_reads_the_tagged_target() {
        match parse(
            "set_favorite",
            json!({"item": {"kind": "album", "ref": "tidal:7"}, "favorite": false}),
        )
        .unwrap()
        {
            RemoteCommand::SetFavorite { item, favorite } => {
                assert_eq!(
                    item,
                    FavoriteTarget::Album {
                        reference: oxitide_core::AlbumRef::tidal(7),
                    }
                );
                assert!(!favorite);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            parse(
                "set_favorite",
                json!({"item": {"kind": "playlist", "ref": "tidal:1"}, "favorite": true})
            )
            .unwrap_err()
            .code,
            "bad_params"
        );
    }

    #[test]
    fn oxitide_playlist_reads_are_allowlisted_clamped_and_the_writes_are_not() {
        let id = "oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90";
        match parse(
            "oxitide_playlist",
            json!({"id": id, "page": {"offset": 5, "limit": 100_000}}),
        )
        .unwrap()
        {
            RemoteCommand::OxitidePlaylist { id: parsed, page } => {
                assert_eq!(parsed.as_str(), id);
                assert_eq!(
                    page,
                    Page {
                        offset: 5,
                        limit: MAX_PAGE_LIMIT
                    },
                    "the phone's clamp"
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(
            parse(
                "oxitide_playlist",
                json!({"id": 5, "page": {"offset": 0, "limit": 1}})
            )
            .unwrap_err()
            .code,
            "bad_params"
        );
        assert!(matches!(
            parse("oxitide_playlists", Value::Null).unwrap(),
            RemoteCommand::OxitidePlaylists
        ));
        for write in [
            "oxitide_playlist_create",
            "oxitide_playlist_update",
            "oxitide_playlist_delete",
            "oxitide_playlist_remove",
            "oxitide_playlist_move",
            "oxitide_playlist_export",
            "oxitide_playlist_import",
        ] {
            assert_eq!(
                parse(write, json!({})).unwrap_err().code,
                "unknown_method",
                "{write} is not reachable from a phone"
            );
        }
    }

    #[test]
    fn a_phone_playlist_add_is_bounded_and_keeps_only_a_trusted_cover() {
        let id = "oxitide:6f1c2f2e-5d0b-4e6a-9d3c-2b8a1f4c7e90";
        let item = |cover: &str| json!({"track_id": "tidal:1", "title": "T", "cover": cover});
        match parse(
            "oxitide_playlist_add",
            json!({"id": id, "items": [
                item("660f113b-e63f-4c2b-a021-33350ca6948b"),
                item("https://evil.example/x.jpg"),
            ]}),
        )
        .unwrap()
        {
            RemoteCommand::OxitidePlaylistAdd {
                id: parsed,
                items,
                position,
            } => {
                assert_eq!(parsed.as_str(), id);
                assert_eq!(position, None, "the end by default");
                assert!(items[0].cover.is_some(), "a TIDAL cover is kept");
                assert!(items[1].cover.is_none(), "any other cover is dropped");
            }
            other => panic!("unexpected {other:?}"),
        }
        let many: Vec<Value> = (0..=MAX_PLAY_ITEMS)
            .map(|_| json!({"track_id": "tidal:1", "title": "T"}))
            .collect();
        assert_eq!(
            parse("oxitide_playlist_add", json!({"id": id, "items": many}))
                .unwrap_err()
                .code,
            "bad_params"
        );
    }

    #[test]
    fn get_favorite_refs_takes_one_bounded_source_key() {
        match parse("get_favorite_refs", json!({"source": "local"})).unwrap() {
            RemoteCommand::GetFavoriteRefs { source } => assert_eq!(source.as_str(), "local"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            parse("get_favorite_refs", json!({"source": "a".repeat(32)})).is_ok(),
            "32 characters is the longest source key"
        );
        for params in [
            json!({"source": "Local"}),
            json!({"source": "a".repeat(33)}),
            json!({"source": ""}),
            json!({}),
        ] {
            assert_eq!(
                parse("get_favorite_refs", params).unwrap_err().code,
                "bad_params"
            );
        }
    }

    #[test]
    fn library_reads_parse_their_bounded_params() {
        match parse(
            "library_albums",
            json!({"source": "local", "query": {
                "sort": "recently_added", "direction": "descending", "genres": ["Jazz"],
                "page": {"offset": 40, "limit": 500}
            }}),
        )
        .unwrap()
        {
            RemoteCommand::LibraryAlbums { source, query } => {
                assert_eq!(source.as_str(), "local");
                assert_eq!(query.sort, AlbumSort::RecentlyAdded);
                assert_eq!(query.direction, SortDirection::Descending);
                assert_eq!(query.genres, ["Jazz"]);
                assert_eq!(
                    query.page,
                    Page {
                        offset: 40,
                        limit: 200
                    },
                    "the limit is clamped, as on the desktop"
                );
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(
            "library_tracks",
            json!({"source": "local", "query": {
                "sort": "album", "direction": "ascending", "filter": "prodigy",
                "artist": "local:3", "page": {"offset": 0, "limit": 0}
            }}),
        )
        .unwrap()
        {
            RemoteCommand::LibraryTracks { query, .. } => {
                assert_eq!(query.filter.as_deref(), Some("prodigy"));
                assert_eq!(query.artist, Some(ArtistRef::new("local", "3").unwrap()));
                assert_eq!(query.album, None);
                assert_eq!(
                    query.page,
                    Page {
                        offset: 0,
                        limit: 1
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(
            "library_artists",
            json!({"source": "local", "query": {
                "include_track_artists": true, "page": {"offset": 10, "limit": 5}
            }}),
        )
        .unwrap()
        {
            RemoteCommand::LibraryArtists { query, .. } => {
                assert!(query.include_track_artists);
                assert_eq!(
                    query.page,
                    Page {
                        offset: 10,
                        limit: 5
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse(
            "library_folder",
            json!({"source": "local", "id": null, "page": {"offset": 0, "limit": 0}}),
        )
        .unwrap()
        {
            RemoteCommand::LibraryFolder { source, id, page } => {
                assert_eq!(source.as_str(), "local");
                assert_eq!(id, None, "null lists the roots");
                assert_eq!(
                    page,
                    Page {
                        offset: 0,
                        limit: 1
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }

        match parse("library_album", json!({"album": "local:7"})).unwrap() {
            RemoteCommand::LibraryAlbum { album } => {
                assert_eq!(album, AlbumRef::new("local", "7").unwrap());
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse("library_artist", json!({"artist": "local:7"})).unwrap() {
            RemoteCommand::LibraryArtist { artist } => {
                assert_eq!(artist, ArtistRef::new("local", "7").unwrap());
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse("library_genres", json!({"source": "local"})).unwrap() {
            RemoteCommand::LibraryGenres { source } => assert_eq!(source.as_str(), "local"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn library_reads_refuse_malformed_params_as_bad_params() {
        for (method, params) in [
            ("library_albums", json!({"source": "local"})),
            (
                "library_albums",
                json!({"source": "Local", "query": {"sort": "title", "direction": "ascending", "page": {"offset": 0, "limit": 1}}}),
            ),
            (
                "library_albums",
                json!({"source": "local", "query": {"sort": "newest", "direction": "ascending", "page": {"offset": 0, "limit": 1}}}),
            ),
            (
                "library_albums",
                json!({"source": "local", "query": "title"}),
            ),
            (
                "library_artists",
                json!({"source": "local", "query": {"include_track_artists": "yes", "page": {"offset": 0, "limit": 1}}}),
            ),
            (
                "library_tracks",
                json!({"source": "local", "query": {"sort": "title", "direction": "ascending", "page": {"offset": -1, "limit": 1}}}),
            ),
            ("library_genres", json!({})),
            (
                "library_folder",
                json!({"source": "local", "id": true, "page": {"offset": 0, "limit": 1}}),
            ),
            ("library_folder", json!({"source": "local", "id": null})),
            ("library_album", json!({"album": true})),
            ("library_album", json!({"album": "no-colon"})),
            ("library_artist", json!({})),
            ("library_artist", json!({"artist": "local:"})),
        ] {
            assert_eq!(
                parse(method, params).unwrap_err().code,
                "bad_params",
                "{method}"
            );
        }
    }

    #[test]
    fn library_text_and_folder_ids_are_bounded_as_on_the_desktop() {
        let tracks = |filter: String| {
            json!({"source": "local", "query": {
                "sort": "title", "direction": "ascending", "filter": filter,
                "page": {"offset": 0, "limit": 10}
            }})
        };
        assert!(parse(
            "library_tracks",
            tracks("x".repeat(commands::LIBRARY_TEXT_MAX_CHARS))
        )
        .is_ok());
        let error = parse(
            "library_tracks",
            tracks("x".repeat(commands::LIBRARY_TEXT_MAX_CHARS + 1)),
        )
        .unwrap_err();
        assert_eq!(error.code, "bad_params");
        assert!(error.message.contains("filter"), "{error}");

        let albums = |genre: String| {
            json!({"source": "local", "query": {
                "sort": "year", "direction": "ascending", "genres": [genre],
                "page": {"offset": 0, "limit": 10}
            }})
        };
        assert!(parse(
            "library_albums",
            albums("x".repeat(commands::LIBRARY_TEXT_MAX_CHARS))
        )
        .is_ok());
        assert_eq!(
            parse(
                "library_albums",
                albums("x".repeat(commands::LIBRARY_TEXT_MAX_CHARS + 1))
            )
            .unwrap_err()
            .code,
            "bad_params"
        );

        let folder =
            |id: String| json!({"source": "local", "id": id, "page": {"offset": 0, "limit": 10}});
        assert!(parse(
            "library_folder",
            folder("a".repeat(commands::LIBRARY_FOLDER_ID_MAX_BYTES))
        )
        .is_ok());
        assert_eq!(
            parse(
                "library_folder",
                folder("a".repeat(commands::LIBRARY_FOLDER_ID_MAX_BYTES + 1))
            )
            .unwrap_err()
            .code,
            "bad_params"
        );

        match parse(
            "library_artists",
            json!({"source": "local", "query": {"include_track_artists": false, "page": {"offset": 0, "limit": 500}}}),
        )
        .unwrap()
        {
            RemoteCommand::LibraryArtists { query, .. } => {
                assert_eq!(query.page.limit, MAX_PAGE_LIMIT);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn cover_analysis_takes_only_tidal_image_ids() {
        for bad in [
            "",
            "../../etc/passwd",
            "http://evil.example/x.jpg",
            "660f113b-e63f-4c2b-a021-33350ca6948",
            "660f113b/e63f/4c2b/a021/33350ca6948b",
        ] {
            let err = parse("analyze_cover", json!({"uuid": bad, "theme": "dark"})).unwrap_err();
            assert_eq!(err.code, "bad_params", "{bad}");
        }
        let sepia = json!({"uuid": "660f113b-e63f-4c2b-a021-33350ca6948b", "theme": "sepia"});
        assert!(parse("analyze_cover", sepia).is_err());
    }

    #[test]
    fn string_ids_cannot_steer_the_api_path() {
        let uuid = "660f113b-e63f-4c2b-a021-33350ca6948b";
        for bad in [
            "",
            "../users/1/favorites",
            "abc?limit=1",
            "abc#",
            "a/b",
            "a b",
            "a%2F..",
            &"x".repeat(65),
        ] {
            for (method, params) in [
                ("get_playlist", json!({"id": bad})),
                ("get_mix", json!({"id": bad})),
                (
                    "get_playlist_tracks_page",
                    json!({"id": bad, "offset": 0, "limit": 10}),
                ),
                (
                    "add_playlist_tracks",
                    json!({"id": bad, "trackIds": [1], "allowDuplicates": false}),
                ),
                ("get_collection_items", json!({"folderId": bad})),
            ] {
                assert_eq!(
                    parse(method, params).unwrap_err().code,
                    "bad_params",
                    "{method} {bad:?}"
                );
            }
        }
        assert!(parse("get_playlist", json!({"id": uuid})).is_ok());
        assert!(parse("get_mix", json!({"id": "0019a8e1b2e7b6c5c3e2b1a0f9e8d7"})).is_ok());
        assert!(parse("get_collection_items", json!({"folderId": "root"})).is_ok());
        assert!(
            parse("get_collection_items", json!({})).is_ok(),
            "no folder means root"
        );
    }

    #[test]
    fn only_tidal_pages_open_by_path() {
        for bad in [
            "",
            "pages/",
            "pages/../users/1",
            "pages/x?limit=1",
            "/pages/x",
            "users/1/favorites",
            "https://evil.example/pages/x",
        ] {
            let err = parse("get_page", json!({"path": bad})).unwrap_err();
            assert_eq!(err.code, "bad_params", "{bad:?}");
        }
        match parse("get_page", json!({"path": "pages/genre_jazz"})).unwrap() {
            RemoteCommand::GetPage { path } => assert_eq!(path, "pages/genre_jazz"),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn phone_supplied_covers_are_limited_to_tidal_images() {
        let uuid = "660f113b-e63f-4c2b-a021-33350ca6948b";
        let cdn = "https://resources.tidal.com/images/a/b/320x320.jpg";
        let mix = "https://images.tidal.com/0/EIAFGIAF/CAEQ?token=abc";
        let params = json!({"items": [
            {"track_id": 1, "title": "a", "cover": uuid},
            {"track_id": 2, "title": "b", "cover": cdn},
            {"track_id": 3, "title": "c", "cover": "http://192.168.1.1/admin"},
            {"track_id": 4, "title": "d", "cover": "https://evil.example/x.png"},
            {"track_id": 5, "title": "e", "cover": mix},
            {"track_id": 6, "title": "f", "cover": "https://images.tidal.com.evil.example/x"},
            {"track_id": 7, "title": "g", "cover": "url:https://evil.example/x.jpg"},
            {"track_id": 8, "title": "h", "cover": "url:https://resources.tidal.com.evil.example/x.jpg"},
            {"track_id": 9, "title": "i", "cover": "tidal:../../x"},
            {"track_id": 10, "title": "j", "cover": "local:abc"}
        ]});
        match parse("queue_add", params).unwrap() {
            RemoteCommand::QueueAdd { items } => {
                let covers: Vec<Option<String>> = items
                    .iter()
                    .map(|i| i.cover.as_ref().map(|cover| cover.as_str().to_string()))
                    .collect();
                assert_eq!(
                    covers,
                    vec![
                        Some(format!("tidal:{uuid}")),
                        Some(format!("url:{cdn}")),
                        None,
                        None,
                        Some(format!("url:{mix}")),
                        None,
                        None,
                        None,
                        None,
                        None
                    ]
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        let params = json!({"items": [{"id": 1, "cover": "http://evil.example/x"}], "start": 0});
        match parse("play_page_items", params).unwrap() {
            RemoteCommand::PlayPageItems { items, .. } => assert_eq!(items[0].cover, None),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// A Local list from the phone (V2-D13): `play_tracks` takes the same items as
    /// `queue_add`, bounded the same way, and a `local:` cover survives only as a
    /// content hash in the form the scanner writes.
    #[test]
    fn a_phone_plays_ready_made_items_and_keeps_a_local_cover_only_as_a_hash() {
        let hash = "aabcdefghijklmnopqrstuvwxy2";
        let params = json!({"start": 1, "shuffle": false, "items": [
            {"track_id": "local:t1", "title": "a", "cover": format!("local:{hash}")},
            {"track_id": "local:t2", "title": "b", "cover": "local:abc"},
            {"track_id": "local:t3", "title": "c", "cover": "local:../../etc/passwd"},
            {"track_id": "local:t4", "title": "d", "cover": format!("local:{hash}/640")},
            {"track_id": "local:t5", "title": "e", "cover": "file:///C:/secret.jpg"}
        ]});
        match parse("play_tracks", params).unwrap() {
            RemoteCommand::PlayTracks {
                items,
                start,
                shuffle,
            } => {
                assert_eq!(start, 1);
                assert_eq!(shuffle, Some(false));
                let covers: Vec<Option<String>> = items
                    .iter()
                    .map(|i| i.cover.as_ref().map(|cover| cover.as_str().to_string()))
                    .collect();
                assert_eq!(
                    covers,
                    vec![Some(format!("local:{hash}")), None, None, None, None]
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        // The cap is queue_add's.
        let many: Vec<Value> = (0..=MAX_PLAY_ITEMS)
            .map(|i| json!({"track_id": format!("local:t{i}"), "title": "x"}))
            .collect();
        assert_eq!(
            parse("play_tracks", json!({"items": many, "start": 0}))
                .unwrap_err()
                .code,
            "bad_params"
        );
        assert!(parse("play_tracks", json!({"items": "no", "start": 0})).is_err());
    }

    #[test]
    fn volume_is_clamped_and_never_persisted() {
        match parse("set_volume", json!({"volume": 3.0})).unwrap() {
            RemoteCommand::SetVolume { volume } => assert_eq!(volume, 1.0),
            other => panic!("unexpected {other:?}"),
        }
        assert!(parse("set_volume", json!({"volume": "loud"})).is_err());
    }

    #[test]
    fn rpc_error_wire_format() {
        let error = RpcError::new("not_logged_in", "sign in on the PC");
        let body = serde_json::to_value(RpcResponse::err(&error)).unwrap();
        assert_eq!(
            body,
            json!({"ok": false, "error": "not_logged_in: sign in on the PC"})
        );
        let body = serde_json::to_value(RpcResponse::ok(json!([1]))).unwrap();
        assert_eq!(body, json!({"ok": true, "result": [1]}));
    }
}
