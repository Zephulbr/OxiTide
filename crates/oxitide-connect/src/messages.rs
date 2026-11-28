//! The JSON messages of a Connect session (spec §4, spike note §2–§3), as
//! TIDAL desktop 2.48.0 sends them and as the bench receiver and the WiiM Pro
//! answered the probe.
//!
//! Outgoing commands are built here as JSON values; [`crate::Session`] adds
//! the `requestId`. Incoming messages are parsed into [`DeviceMessage`]:
//! unknown fields are ignored, unknown commands dropped, and every id the
//! device may send as a number or a string is read as a string.

use std::fmt;

use oxitide_core::Quality;
use oxitide_tidal::connect_queue::RepeatMode;
use serde_json::{json, Map, Value};

use crate::ids::{Present, SessionId};

/// `appId` / `appName` in `startSession`, as TIDAL desktop sends them.
const APP: &str = "tidal";
/// `authServerUrl` of TIDAL's controller config. `serverInfo.js` strips the
/// trailing slash from `serverUrl` only, so this one keeps it.
const AUTH_SERVER_URL: &str = "https://auth.tidal.com/v1/oauth2/token/";
const CONTENT_SERVER_URL: &str = "https://api.tidal.com/v1";
const QUEUE_SERVER_URL: &str = "https://connectqueue.tidal.com/v1/queues";
/// How far around the current item the device reads the cloud queue.
const WINDOW: u32 = 10;

/// What kind of media an item is (`mediaType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaType {
    #[default]
    Track,
    Video,
}

impl MediaType {
    fn code(self) -> u8 {
        match self {
            MediaType::Track => 0,
            MediaType::Video => 1,
        }
    }
}

/// Cover art URLs the device may show (320, 640 and 1280 px).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Images {
    pub low: String,
    pub medium: String,
    pub high: String,
}

/// An item's display metadata (`mediaInfo.metadata`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Metadata {
    pub title: String,
    pub artists: Vec<String>,
    pub album_title: Option<String>,
    pub duration_ms: Option<u64>,
    pub images: Option<Images>,
}

/// One cloud-queue item (`currentMediaInfo`, `selectQueueItem`'s
/// `mediaInfo`, `notifyMediaChanged`). `Debug` omits the queue item id.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct MediaInfo {
    /// The cloud queue item id.
    pub item_id: String,
    /// The TIDAL track id.
    pub media_id: String,
    pub media_type: MediaType,
    pub metadata: Metadata,
}

impl fmt::Debug for MediaInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaInfo")
            .field("item_id", &"<redacted>")
            .field("media_id", &self.media_id)
            .field("media_type", &self.media_type)
            .field("metadata", &self.metadata)
            .finish()
    }
}

impl MediaInfo {
    fn to_json(&self) -> Value {
        let m = &self.metadata;
        let mut metadata = json!({
            "title": m.title,
            "artists": m.artists,
        });
        if let Some(album) = &m.album_title {
            metadata["albumTitle"] = json!(album);
        }
        if let Some(ms) = m.duration_ms {
            metadata["duration"] = json!(ms);
        }
        if let Some(images) = &m.images {
            metadata["images"] = json!({
                "low": images.low,
                "medium": images.medium,
                "high": images.high,
            });
        }
        json!({
            "itemId": self.item_id,
            "mediaId": self.media_id,
            "mediaType": self.media_type.code(),
            "metadata": metadata,
        })
    }

    fn from_json(v: &Value) -> Self {
        let meta = v.get("metadata");
        let text = |key: &str| meta.and_then(|m| m.get(key)).and_then(Value::as_str);
        let artists = meta
            .and_then(|m| m.get("artists"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        x.as_str()
                            .or_else(|| x.get("name").and_then(Value::as_str))
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            item_id: id_string(v.get("itemId")).unwrap_or_default(),
            media_id: id_string(v.get("mediaId")).unwrap_or_default(),
            media_type: match v.get("mediaType").and_then(Value::as_u64) {
                Some(1) => MediaType::Video,
                _ => MediaType::Track,
            },
            metadata: Metadata {
                title: text("title").unwrap_or_default().to_string(),
                artists,
                album_title: text("albumTitle").map(str::to_string),
                duration_ms: meta.and_then(|m| m.get("duration")).and_then(as_u64),
                images: None,
            },
        }
    }
}

/// What `loadCloudQueue` hands the device: the cloud queue and where to start.
#[derive(Clone, PartialEq, Eq)]
pub struct Load {
    pub queue_id: String,
    /// The item to start at (it must be in the queue).
    pub current: MediaInfo,
    pub position_ms: u64,
    /// Start playing on its own. The bench receiver did not always obey it,
    /// so the caller sends `play` when no PLAYING follows (TC-D13).
    pub autoplay: bool,
    pub repeat: RepeatMode,
}

impl fmt::Debug for Load {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Load")
            .field("queue_id", &"<redacted>")
            .field("current", &self.current)
            .field("position_ms", &self.position_ms)
            .field("autoplay", &self.autoplay)
            .field("repeat", &self.repeat)
            .finish()
    }
}

/// The access token and stream quality the server infos carry. `Debug`
/// omits the token.
#[derive(Clone, PartialEq, Eq)]
pub struct ServerAuth {
    pub access_token: String,
    pub quality: Quality,
}

impl fmt::Debug for ServerAuth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerAuth")
            .field("access_token", &"<redacted>")
            .field("quality", &self.quality)
            .finish()
    }
}

/// One `*ServerInfo` object. Only the access token goes in: the
/// `refreshToken` stays empty, as TIDAL desktop sends it (TC-D2); the device
/// swaps the token for its own (`switch_client`).
fn server_info(server_url: &str, token: &str, query: Value) -> Value {
    json!({
        "serverUrl": server_url,
        "httpHeaderFields": [],
        "queryParameters": query,
        "authInfo": {
            "oauthServerInfo": {
                "serverUrl": AUTH_SERVER_URL,
                "authInfo": {
                    "headerAuth": format!("Bearer {token}"),
                    "oauthParameters": {"accessToken": token, "refreshToken": ""},
                },
                "formParameters": {"grant_type": "switch_client", "scope": "r_usr"},
                "httpHeaderFields": [],
            }
        },
    })
}

/// `contentServerInfo` and `queueServerInfo`.
fn server_infos(auth: &ServerAuth) -> (Value, Value) {
    let quality = oxitide_tidal::stream::tidal_param(auth.quality);
    (
        server_info(
            CONTENT_SERVER_URL,
            &auth.access_token,
            json!({"audiomode": "STEREO", "audioquality": quality}),
        ),
        server_info(QUEUE_SERVER_URL, &auth.access_token, json!({})),
    )
}

/// A command for the device. `name` is the `command` value, which is also
/// what logs and errors say.
pub(crate) struct Outgoing {
    pub name: &'static str,
    pub body: Value,
    /// Whether the command carries a `requestId` and gets a
    /// `notifyRequestResult`. `startSession` and `endSession` do not.
    pub request: bool,
}

fn command(name: &'static str, fields: Value) -> Outgoing {
    let mut body = match fields {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    body.insert("command".into(), json!(name));
    Outgoing {
        name,
        body: Value::Object(body),
        request: true,
    }
}

pub(crate) fn start_session(user_id: &str) -> Outgoing {
    Outgoing {
        request: false,
        ..command(
            "startSession",
            json!({"appId": APP, "appName": APP, "sessionCredential": user_id}),
        )
    }
}

pub(crate) fn end_session(session: &SessionId, stop_casting: bool) -> Outgoing {
    Outgoing {
        request: false,
        ..command(
            "endSession",
            json!({"sessionId": session.as_str(), "stopCasting": stop_casting}),
        )
    }
}

pub(crate) fn load_cloud_queue(load: &Load, auth: &ServerAuth) -> Outgoing {
    let (content, queue) = server_infos(auth);
    command(
        "loadCloudQueue",
        json!({
            "autoplay": load.autoplay,
            "position": load.position_ms,
            "currentMediaInfo": load.current.to_json(),
            "queueInfo": {
                "queueId": load.queue_id,
                "repeatMode": load.repeat,
                // OxiTide pushes its play order linear (spec §5.3).
                "shuffled": false,
                "maxAfterSize": WINDOW,
                "maxBeforeSize": WINDOW,
            },
            "contentServerInfo": content,
            "queueServerInfo": queue,
        }),
    )
}

pub(crate) fn update_server_info(auth: &ServerAuth) -> Outgoing {
    let (content, queue) = server_infos(auth);
    command(
        "updateServerInfo",
        json!({"contentServerInfo": content, "queueServerInfo": queue}),
    )
}

pub(crate) fn play() -> Outgoing {
    command("play", json!({}))
}

pub(crate) fn pause() -> Outgoing {
    command("pause", json!({}))
}

pub(crate) fn seek(position_ms: u64) -> Outgoing {
    command("seek", json!({"position": position_ms}))
}

/// The policy TIDAL desktop's `selectItem` sends.
pub(crate) fn select_queue_item(media: &MediaInfo) -> Outgoing {
    command(
        "selectQueueItem",
        json!({
            "mediaInfo": media.to_json(),
            "policy": {"canNext": true, "canPrevious": true},
        }),
    )
}

/// `level` is the device's 0–1 volume (the WiiM reported 0.2 and 0.31).
pub(crate) fn set_volume(level: f32) -> Outgoing {
    let level = (f64::from(level.clamp(0.0, 1.0)) * 1000.0).round() / 1000.0;
    command("setVolume", json!({"level": level}))
}

pub(crate) fn set_mute(mute: bool) -> Outgoing {
    command("setMute", json!({"mute": mute}))
}

/// The queue API's `off` / `all` / `one`, which the bench receiver accepted
/// (probe 2, P2); TIDAL desktop's own values are unread.
pub(crate) fn set_repeat_mode(mode: RepeatMode) -> Outgoing {
    command("setRepeatMode", json!({"repeatMode": mode}))
}

pub(crate) fn refresh_queue(queue_id: &str) -> Outgoing {
    command("refreshQueue", json!({"queueId": queue_id}))
}

/// The device's playback state (`playerState`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerState {
    Playing,
    Paused,
    Buffering,
    Idle,
    Stopped,
    /// A state this crate does not know.
    Unknown,
}

impl PlayerState {
    fn parse(s: &str) -> Self {
        match s.to_ascii_uppercase().as_str() {
            "PLAYING" => PlayerState::Playing,
            "PAUSED" => PlayerState::Paused,
            "BUFFERING" => PlayerState::Buffering,
            "IDLE" => PlayerState::Idle,
            "STOPPED" => PlayerState::Stopped,
            _ => PlayerState::Unknown,
        }
    }
}

/// The device's queue settings (`notifyQueueChanged`'s `queueInfo`).
/// `Debug` omits the queue id.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct QueueInfo {
    pub queue_id: Option<String>,
    pub repeat: Option<RepeatMode>,
    pub shuffled: Option<bool>,
}

impl fmt::Debug for QueueInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QueueInfo")
            .field("queue_id", &Present(&self.queue_id))
            .field("repeat", &self.repeat)
            .field("shuffled", &self.shuffled)
            .finish()
    }
}

impl QueueInfo {
    fn from_json(v: Option<&Value>) -> Self {
        let Some(v) = v else {
            return Self::default();
        };
        Self {
            queue_id: id_string(v.get("queueId")),
            repeat: v
                .get("repeatMode")
                .and_then(|r| serde_json::from_value(r.clone()).ok()),
            shuffled: v.get("shuffled").and_then(Value::as_bool),
        }
    }
}

/// `notifyContentServerError` / `notifyQueueServerError`: the numbers only.
/// The device's `details` can quote the request it made, token included, so
/// none of its text is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ServerError {
    pub error_code: Option<i64>,
    /// The HTTP status the device got (`details.code`, or the `status` in
    /// the JSON its `details.description` holds).
    pub status: Option<i64>,
    /// TIDAL's `subStatus`, when the description has one.
    pub sub_status: Option<i64>,
}

impl ServerError {
    fn from_json(msg: &Value) -> Self {
        let details = msg.get("details");
        let description = details
            .and_then(|d| d.get("description"))
            .and_then(|d| match d {
                Value::String(s) => serde_json::from_str::<Value>(s).ok(),
                other => Some(other.clone()),
            });
        let from_description = |key: &str| {
            description
                .as_ref()
                .and_then(|d| d.get(key))
                .and_then(as_i64)
        };
        Self {
            error_code: msg.get("errorCode").and_then(as_i64),
            status: details
                .and_then(|d| d.get("code"))
                .and_then(as_i64)
                .or_else(|| from_description("status")),
            sub_status: from_description("subStatus"),
        }
    }
}

/// A message from the device.
#[derive(Debug, Clone, PartialEq)]
pub enum DeviceMessage {
    /// `notifySessionStarted`. `joined` is true when the device resumed an
    /// earlier session (the bench, after a dropped controller).
    SessionStarted { session_id: SessionId, joined: bool },
    /// `notifySessionEnded` (after `endSession`, or the device ended it).
    SessionEnded { suspended: Option<bool> },
    /// `notifyPlayerStatusChanged`: about every 0.5 s while playing (WiiM).
    PlayerStatus {
        state: PlayerState,
        progress_ms: Option<u64>,
        duration_ms: Option<u64>,
    },
    /// `notifyMediaChanged`: the device moved to this item.
    MediaChanged(MediaInfo),
    /// `notifyQueueChanged`.
    QueueChanged(QueueInfo),
    /// `notifyQueueItemsChanged`: the device re-read the queue's items.
    QueueItemsChanged(QueueInfo),
    /// `notifyDeviceStatusChanged`: the device's volume (0–1) and mute.
    DeviceStatus {
        level: Option<f32>,
        mute: Option<bool>,
    },
    /// `notifyRequestResult` for the command with this `requestId`. The
    /// command's own call already returned it; it is passed on for the log.
    RequestResult { request_id: u64, result_code: i64 },
    /// `notifyContentServerError`: the device could not use the content API.
    ContentServerError(ServerError),
    /// `notifyQueueServerError`: the device could not read the cloud queue.
    QueueServerError(ServerError),
}

/// What a text frame from the device turned out to be.
pub(crate) enum Incoming {
    Message(DeviceMessage),
    /// A JSON object whose `command` this crate does not handle (or none).
    /// Holds the name, cut to a safe log form.
    Unknown(String),
    /// Not JSON, or not an object.
    Invalid,
}

pub(crate) fn parse(text: &str) -> Incoming {
    let Ok(msg) = serde_json::from_str::<Value>(text) else {
        return Incoming::Invalid;
    };
    if !msg.is_object() {
        return Incoming::Invalid;
    }
    let command = msg.get("command").and_then(Value::as_str).unwrap_or("");
    let message = match command {
        "notifySessionStarted" => DeviceMessage::SessionStarted {
            session_id: SessionId::new(id_string(msg.get("sessionId")).unwrap_or_default()),
            joined: msg.get("joined").and_then(Value::as_bool).unwrap_or(false),
        },
        "notifySessionEnded" => DeviceMessage::SessionEnded {
            suspended: msg.get("suspended").and_then(Value::as_bool),
        },
        "notifyPlayerStatusChanged" => DeviceMessage::PlayerStatus {
            state: msg
                .get("playerState")
                .and_then(Value::as_str)
                .map(PlayerState::parse)
                .unwrap_or(PlayerState::Unknown),
            progress_ms: msg.get("progress").and_then(as_u64),
            duration_ms: msg.get("duration").and_then(as_u64),
        },
        "notifyMediaChanged" => DeviceMessage::MediaChanged(MediaInfo::from_json(
            msg.get("mediaInfo").unwrap_or(&Value::Null),
        )),
        "notifyQueueChanged" => {
            DeviceMessage::QueueChanged(QueueInfo::from_json(msg.get("queueInfo")))
        }
        "notifyQueueItemsChanged" => {
            DeviceMessage::QueueItemsChanged(QueueInfo::from_json(msg.get("queueInfo")))
        }
        "notifyDeviceStatusChanged" => {
            let volume = msg.get("volume");
            let level = volume
                .and_then(|v| v.get("level").or(Some(v)))
                .and_then(Value::as_f64)
                .map(|l| l.clamp(0.0, 1.0) as f32);
            let mute = volume
                .and_then(|v| v.get("mute"))
                .or_else(|| msg.get("mute"))
                .and_then(Value::as_bool);
            DeviceMessage::DeviceStatus { level, mute }
        }
        "notifyRequestResult" => {
            let Some(request_id) = msg.get("requestId").and_then(as_u64) else {
                return Incoming::Unknown(command.into());
            };
            DeviceMessage::RequestResult {
                request_id,
                // A missing or unreadable code is not a success.
                result_code: msg.get("resultCode").and_then(as_i64).unwrap_or(-1),
            }
        }
        "notifyContentServerError" => {
            DeviceMessage::ContentServerError(ServerError::from_json(&msg))
        }
        "notifyQueueServerError" => DeviceMessage::QueueServerError(ServerError::from_json(&msg)),
        other => return Incoming::Unknown(log_safe_name(other)),
    };
    Incoming::Message(message)
}

/// A device-sent command name as a log may show it: ASCII letters only (no
/// digits, so no id or address survives), at most 48 of them.
fn log_safe_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .filter(char::is_ascii_alphabetic)
        .take(48)
        .collect();
    if safe.is_empty() {
        "<none>".into()
    } else {
        safe
    }
}

fn id_string(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn as_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_f64().filter(|f| *f >= 0.0).map(|f| f.round() as u64))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

fn as_i64(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{fixture, fixtures, FAKE_TOKEN, FAKE_USER};

    fn message(text: &str) -> DeviceMessage {
        match parse(text) {
            Incoming::Message(m) => m,
            Incoming::Unknown(name) => panic!("unknown {name}: {text}"),
            Incoming::Invalid => panic!("invalid: {text}"),
        }
    }

    fn media() -> MediaInfo {
        MediaInfo {
            item_id: "item-1".into(),
            media_id: "1001".into(),
            media_type: MediaType::Track,
            metadata: Metadata {
                title: "Song".into(),
                artists: vec!["Artist".into()],
                album_title: Some("Album".into()),
                duration_ms: Some(200_000),
                images: Some(Images {
                    low: "l".into(),
                    medium: "m".into(),
                    high: "h".into(),
                }),
            },
        }
    }

    fn auth() -> ServerAuth {
        ServerAuth {
            access_token: FAKE_TOKEN.into(),
            quality: Quality::Lossless,
        }
    }

    #[test]
    fn start_session_sends_the_user_id_as_the_credential() {
        let out = start_session(FAKE_USER);
        assert!(!out.request);
        assert_eq!(
            out.body,
            json!({"command": "startSession", "appId": "tidal", "appName": "tidal", "sessionCredential": FAKE_USER})
        );
    }

    #[test]
    fn end_session_names_the_session() {
        let out = end_session(&SessionId::new("s-1"), true);
        assert!(!out.request);
        assert_eq!(
            out.body,
            json!({"command": "endSession", "sessionId": "s-1", "stopCasting": true})
        );
    }

    #[test]
    fn load_cloud_queue_has_the_shape_tidal_desktop_sends() {
        let load = Load {
            queue_id: "queue-1".into(),
            current: media(),
            position_ms: 12_000,
            autoplay: true,
            repeat: RepeatMode::All,
        };
        let out = load_cloud_queue(&load, &auth());
        assert!(out.request);
        let b = &out.body;
        assert_eq!(b["command"], "loadCloudQueue");
        assert_eq!(b["autoplay"], true);
        assert_eq!(b["position"], 12_000);
        assert_eq!(
            b["queueInfo"],
            json!({"queueId": "queue-1", "repeatMode": "all", "shuffled": false, "maxAfterSize": 10, "maxBeforeSize": 10})
        );
        assert_eq!(
            b["currentMediaInfo"],
            json!({"itemId": "item-1", "mediaId": "1001", "mediaType": 0, "metadata": {
                "title": "Song", "artists": ["Artist"], "albumTitle": "Album", "duration": 200_000,
                "images": {"low": "l", "medium": "m", "high": "h"}}})
        );
        let content = &b["contentServerInfo"];
        assert_eq!(content["serverUrl"], "https://api.tidal.com/v1");
        assert_eq!(
            content["queryParameters"],
            json!({"audiomode": "STEREO", "audioquality": "LOSSLESS"})
        );
        let oauth = &content["authInfo"]["oauthServerInfo"];
        assert_eq!(
            oauth["serverUrl"],
            "https://auth.tidal.com/v1/oauth2/token/"
        );
        assert_eq!(
            oauth["formParameters"],
            json!({"grant_type": "switch_client", "scope": "r_usr"})
        );
        assert_eq!(
            oauth["authInfo"]["headerAuth"],
            format!("Bearer {FAKE_TOKEN}")
        );
        assert_eq!(
            oauth["authInfo"]["oauthParameters"],
            json!({"accessToken": FAKE_TOKEN, "refreshToken": ""}),
            "an access token only, never a refresh token"
        );
        let queue = &b["queueServerInfo"];
        assert_eq!(
            queue["serverUrl"],
            "https://connectqueue.tidal.com/v1/queues"
        );
        assert_eq!(queue["queryParameters"], json!({}));
    }

    #[test]
    fn transport_commands_have_their_fields() {
        let cases = [
            (play(), json!({"command": "play"})),
            (pause(), json!({"command": "pause"})),
            (seek(30_500), json!({"command": "seek", "position": 30_500})),
            (
                set_volume(0.15),
                json!({"command": "setVolume", "level": 0.15}),
            ),
            (
                set_volume(1.7),
                json!({"command": "setVolume", "level": 1.0}),
            ),
            (set_mute(true), json!({"command": "setMute", "mute": true})),
            (
                set_repeat_mode(RepeatMode::One),
                json!({"command": "setRepeatMode", "repeatMode": "one"}),
            ),
            (
                refresh_queue("queue-1"),
                json!({"command": "refreshQueue", "queueId": "queue-1"}),
            ),
        ];
        for (out, expected) in cases {
            assert!(out.request, "{}", out.name);
            assert_eq!(out.body, expected);
        }
        let select = select_queue_item(&media());
        assert_eq!(select.body["mediaInfo"]["itemId"], "item-1");
        assert_eq!(
            select.body["policy"],
            json!({"canNext": true, "canPrevious": true})
        );
        let update = update_server_info(&ServerAuth {
            access_token: FAKE_TOKEN.into(),
            quality: Quality::Max,
        });
        assert_eq!(
            update.body["contentServerInfo"]["queryParameters"]["audioquality"],
            "HI_RES_LOSSLESS"
        );
        assert!(update.body.get("queueServerInfo").is_some());
    }

    #[test]
    fn the_recorded_device_messages_parse() {
        let parsed: Vec<DeviceMessage> = fixtures().iter().map(|t| message(t)).collect();
        assert!(parsed.len() >= 12, "{}", parsed.len());
        assert_eq!(
            message(&fixture("session_started_new")),
            DeviceMessage::SessionStarted {
                session_id: SessionId::new("00000000-0000-4000-8000-00000000a001"),
                joined: false
            }
        );
        assert_eq!(
            message(&fixture("session_started_joined")),
            DeviceMessage::SessionStarted {
                session_id: SessionId::new("00000000-0000-4000-8000-00000000a001"),
                joined: true
            }
        );
        assert_eq!(
            message(&fixture("status_playing")),
            DeviceMessage::PlayerStatus {
                state: PlayerState::Playing,
                progress_ms: Some(12_345),
                duration_ms: None
            }
        );
        let DeviceMessage::MediaChanged(m) = message(&fixture("media_changed")) else {
            panic!()
        };
        assert_eq!(m.item_id, "00000000-0000-4000-8000-0000000b0002");
        assert_eq!(m.media_id, "1002");
        assert_eq!(m.metadata.title, "Fake Song Two");
        assert_eq!(m.metadata.artists, vec!["Fake Artist".to_string()]);
        assert_eq!(m.metadata.duration_ms, Some(201_000));
        assert_eq!(
            message(&fixture("queue_changed")),
            DeviceMessage::QueueChanged(QueueInfo {
                queue_id: Some("00000000-0000-4000-8000-0000000c0001".into()),
                repeat: Some(RepeatMode::All),
                shuffled: Some(false),
            })
        );
        assert_eq!(
            message(&fixture("device_status")),
            DeviceMessage::DeviceStatus {
                level: Some(0.2),
                mute: Some(false)
            }
        );
        assert_eq!(
            message(&fixture("request_result_error")),
            DeviceMessage::RequestResult {
                request_id: 5,
                result_code: 3
            }
        );
        assert_eq!(
            message(&fixture("session_ended")),
            DeviceMessage::SessionEnded {
                suspended: Some(false)
            }
        );
        assert_eq!(
            message(&fixture("content_server_error")),
            DeviceMessage::ContentServerError(ServerError {
                error_code: Some(3),
                status: Some(401),
                sub_status: Some(11003),
            })
        );
    }

    #[test]
    fn numbers_and_strings_are_read_alike() {
        assert_eq!(
            message(r#"{"command":"notifyRequestResult","requestId":"7","resultCode":"0"}"#),
            DeviceMessage::RequestResult {
                request_id: 7,
                result_code: 0
            }
        );
        let DeviceMessage::MediaChanged(m) =
            message(r#"{"command":"notifyMediaChanged","mediaInfo":{"itemId":42,"mediaId":1001}}"#)
        else {
            panic!()
        };
        assert_eq!((m.item_id.as_str(), m.media_id.as_str()), ("42", "1001"));
        assert_eq!(
            message(r#"{"command":"notifyDeviceStatusChanged","volume":0.31,"mute":true}"#),
            DeviceMessage::DeviceStatus {
                level: Some(0.31),
                mute: Some(true)
            }
        );
    }

    #[test]
    fn unknown_fields_are_ignored_and_unknown_commands_dropped() {
        assert_eq!(
            message(
                r#"{"command":"notifyPlayerStatusChanged","playerState":"paused","progress":10,"extra":{"deep":[1,2]},"hasNextMedia":true}"#
            ),
            DeviceMessage::PlayerStatus {
                state: PlayerState::Paused,
                progress_ms: Some(10),
                duration_ms: None
            }
        );
        assert!(matches!(
            parse(r#"{"command":"notifySomethingNew","x":1}"#),
            Incoming::Unknown(n) if n == "notifySomethingNew"
        ));
        assert!(matches!(
            parse(r#"{"command":"evil\n<script>192.168.1.9"}"#),
            Incoming::Unknown(n) if n == "evilscript"
        ));
        assert!(matches!(parse(r#"{"no":"command"}"#), Incoming::Unknown(n) if n == "<none>"));
        assert!(matches!(parse("not json"), Incoming::Invalid));
        assert!(matches!(parse("[1,2]"), Incoming::Invalid));
        assert!(matches!(
            parse(r#"{"command":"notifyPlayerStatusChanged","playerState":"WARPING"}"#),
            Incoming::Message(DeviceMessage::PlayerStatus {
                state: PlayerState::Unknown,
                ..
            })
        ));
    }

    #[test]
    fn debug_output_carries_no_ids_or_tokens() {
        let shown = format!(
            "{:?} {:?} {:?} {:?}",
            media(),
            Load {
                queue_id: "queue-1".into(),
                current: media(),
                position_ms: 0,
                autoplay: false,
                repeat: RepeatMode::Off
            },
            auth(),
            message(&fixture("queue_changed")),
        );
        for secret in ["item-1", "queue-1", FAKE_TOKEN, "0000000c0001"] {
            assert!(!shown.contains(secret), "{secret} in {shown}");
        }
        assert!(shown.contains("1001"), "track ids are catalog ids: {shown}");
    }
}
