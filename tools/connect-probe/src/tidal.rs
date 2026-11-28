//! The HTTP side: OxiTide's saved login (read-only), the account session, a
//! few tracks, and the cloud queue the receiver plays from.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};

pub const API: &str = "https://api.tidal.com/v1";
pub const QUEUE_API: &str = "https://connectqueue.tidal.com/v1";
/// What TIDAL desktop sends the receiver (`serverInfo.js` strips the trailing
/// slash from `serverUrl` only, so the auth URL keeps its slash).
pub const AUTH_SERVER_URL: &str = "https://auth.tidal.com/v1/oauth2/token/";
pub const CONTENT_SERVER_URL: &str = "https://api.tidal.com/v1";
pub const QUEUE_SERVER_URL: &str = "https://connectqueue.tidal.com/v1/queues";

/// Minimum lifetime left on the saved access token. The probe never refreshes
/// it (that would write a new login that OxiTide does not know about).
const MIN_TOKEN_SECONDS: i64 = 15 * 60;

#[derive(Deserialize)]
struct SavedTokens {
    access_token: String,
    #[serde(default)]
    expires_at: Option<i64>,
}

#[derive(Clone)]
pub struct Login {
    pub access_token: String,
    pub minutes_left: Option<i64>,
    /// Unix seconds, as OxiTide saved it.
    pub expires_at: Option<i64>,
}

/// Reads OxiTide's saved login from the OS keyring (service `oxitide`, user
/// `tidal`, as OxiTide 1.x writes it), whatever its lifetime. Never writes.
pub fn read_login(service: &str) -> Result<Login> {
    let entry = keyring::Entry::new(service, "tidal").context("keyring unavailable")?;
    let json = match entry.get_password() {
        Ok(json) => json,
        Err(keyring::Error::NoEntry) => bail!(
            "no OxiTide login found (keyring service '{service}'). Open OxiTide, sign in, then rerun."
        ),
        Err(e) => bail!("could not read OxiTide's saved login: {e}"),
    };
    let saved: SavedTokens =
        serde_json::from_str(&json).context("OxiTide's saved login has an unexpected format")?;
    let now = unix_now();
    Ok(Login {
        access_token: saved.access_token,
        minutes_left: saved.expires_at.map(|at| (at - now) / 60),
        expires_at: saved.expires_at,
    })
}

/// [`read_login`], refusing a login with less than 15 minutes left.
pub fn load_login(service: &str) -> Result<Login> {
    load_login_for(service, MIN_TOKEN_SECONDS)
}

/// [`read_login`], refusing a login with less than `min_s` seconds left.
pub fn load_login_for(service: &str, min_s: i64) -> Result<Login> {
    let login = read_login(service)?;
    if let Some(at) = login.expires_at {
        let left = at - unix_now();
        if left < min_s {
            bail!(
                "OxiTide's saved login expires too soon ({} min left). Open OxiTide and let it \
                 load (it renews the login on start), close it again, then rerun.",
                left.max(0) / 60
            );
        }
    }
    Ok(login)
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

#[derive(Debug, Clone, Deserialize)]
pub struct Session {
    #[serde(rename = "userId")]
    pub user_id: u64,
    #[serde(rename = "countryCode")]
    pub country_code: String,
    #[serde(rename = "sessionId")]
    pub session_id: String,
}

pub async fn fetch_session(http: &reqwest::Client, token: &str) -> Result<Session> {
    let resp = http
        .get(format!("{API}/sessions"))
        .bearer_auth(token)
        .send()
        .await?;
    let body = expect_ok(resp, "GET /v1/sessions").await?;
    Ok(serde_json::from_value(body)?)
}

#[derive(Debug, Clone)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artists: Vec<String>,
    pub album_id: u64,
    pub album_title: String,
    pub cover: Option<String>,
    pub duration_s: u64,
}

impl Track {
    fn from_json(v: &Value) -> Option<Self> {
        Some(Self {
            id: v.get("id")?.as_u64()?,
            title: v.get("title")?.as_str()?.to_string(),
            artists: v
                .get("artists")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.get("name").and_then(Value::as_str))
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default(),
            album_id: v.pointer("/album/id").and_then(Value::as_u64).unwrap_or(0),
            album_title: v
                .pointer("/album/title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            cover: v
                .pointer("/album/cover")
                .and_then(Value::as_str)
                .map(str::to_string),
            duration_s: v.get("duration").and_then(Value::as_u64).unwrap_or(0),
        })
    }

    fn streamable(v: &Value) -> bool {
        v.get("allowStreaming").and_then(Value::as_bool) != Some(false)
            && v.get("streamReady").and_then(Value::as_bool) != Some(false)
    }

    /// The `images` object TIDAL's web player builds for Connect metadata.
    pub fn images(&self) -> Value {
        let Some(cover) = &self.cover else {
            return Value::Null;
        };
        let base = format!(
            "https://resources.tidal.com/images/{}",
            cover.replace('-', "/")
        );
        let size =
            |px: u32| json!({"height": px, "url": format!("{base}/{px}x{px}.jpg"), "width": px});
        json!({"high": size(1280), "low": size(320), "medium": size(640)})
    }
}

/// Streamable tracks: the ids given (at least `min`), or up to `want` hits of
/// a search, one per title (a search can return the same song under several
/// ids, which would make a queue's items hard to tell apart).
pub async fn pick_tracks(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    ids: &[u64],
    want: usize,
    min: usize,
) -> Result<Vec<Track>> {
    if !ids.is_empty() && ids.len() < min {
        bail!("--tracks needs at least {min} ids for this command");
    }
    if !ids.is_empty() {
        let mut tracks = Vec::new();
        for id in ids {
            let resp = http
                .get(format!("{API}/tracks/{id}"))
                .query(&[("countryCode", country)])
                .bearer_auth(token)
                .send()
                .await?;
            let body = expect_ok(resp, "GET /v1/tracks/{id}").await?;
            tracks.push(Track::from_json(&body).context("unexpected track shape")?);
        }
        return Ok(tracks);
    }
    let limit = want.clamp(20, 100).to_string();
    let resp = http
        .get(format!("{API}/search/tracks"))
        .query(&[
            ("query", "Daft Punk"),
            ("limit", limit.as_str()),
            ("countryCode", country),
        ])
        .bearer_auth(token)
        .send()
        .await?;
    let body = expect_ok(resp, "GET /v1/search/tracks").await?;
    let mut tracks: Vec<Track> = Vec::new();
    for v in body
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if !Track::streamable(v) {
            continue;
        }
        let Some(t) = Track::from_json(v) else {
            continue;
        };
        let title = t.title.to_lowercase();
        if tracks
            .iter()
            .any(|k| k.id == t.id || k.title.to_lowercase() == title)
        {
            continue;
        }
        tracks.push(t);
        if tracks.len() == want {
            break;
        }
    }
    if tracks.len() < min {
        bail!(
            "search returned fewer than {min} streamable tracks; rerun with --tracks <id,id,...>"
        );
    }
    Ok(tracks)
}

#[derive(Debug, Clone)]
pub struct QueueItem {
    pub id: String,
    pub media_id: String,
}

#[derive(Debug, Clone)]
pub struct CloudQueue {
    pub id: String,
    pub items: Vec<QueueItem>,
    pub position: usize,
    pub repeat_mode: String,
    pub shuffled: bool,
    /// The last `ETag` the queue server returned: the next write's `If-Match`.
    pub etag: Option<String>,
}

fn queue_params(country: &str) -> [(&'static str, String); 3] {
    [
        ("countryCode", country.to_string()),
        ("locale", "en_US".to_string()),
        ("deviceType", "DESKTOP".to_string()),
    ]
}

fn as_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// One new queue item, as TIDAL's web player sends it.
fn new_item(t: &Track, original_order: usize) -> Value {
    json!({
        "media_id": t.id.to_string(),
        "properties": {
            "active": "false",
            "original_order": original_order.to_string(),
            "source_id": t.album_id.to_string(),
            "source_type": "ALBUM",
        },
        "type": "track",
    })
}

fn etag_of(resp: &reqwest::Response) -> Option<String> {
    resp.headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
}

/// TIDAL sends at most this many items per queue request.
pub const MAX_ITEMS_PER_REQUEST: usize = 100;

/// `POST /v1/queues`, with the body TIDAL's web player sends (at most 100
/// items; `repeat` is `off`, `all` or `one`).
pub async fn create_queue(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    tracks: &[Track],
    repeat: &str,
) -> Result<CloudQueue> {
    if tracks.len() > MAX_ITEMS_PER_REQUEST {
        bail!("a cloud queue is created with at most {MAX_ITEMS_PER_REQUEST} items");
    }
    let items: Vec<Value> = tracks
        .iter()
        .enumerate()
        .map(|(i, t)| new_item(t, i))
        .collect();
    let body = json!({
        "items": items,
        "properties": {"position": 0},
        "repeat_mode": repeat,
        "shuffled": false,
    });
    let resp = http
        .post(format!("{QUEUE_API}/queues"))
        .query(&queue_params(country))
        .bearer_auth(token)
        .json(&body)
        .send()
        .await?;
    let etag = etag_of(&resp);
    let v = expect_ok(resp, "POST connectqueue /v1/queues").await?;
    let id = as_string(v.get("id"));
    if id.is_empty() {
        bail!("cloud queue response has no id");
    }
    let items = parse_items(&v);
    let position = as_string(v.pointer("/properties/position"))
        .parse()
        .unwrap_or(0);
    Ok(CloudQueue {
        id,
        items,
        position,
        repeat_mode: v
            .get("repeat_mode")
            .and_then(Value::as_str)
            .unwrap_or("off")
            .to_string(),
        shuffled: v.get("shuffled").and_then(Value::as_bool).unwrap_or(false),
        etag,
    })
}

fn parse_items(v: &Value) -> Vec<QueueItem> {
    v.get("items")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|it| QueueItem {
                    id: as_string(it.get("id")),
                    media_id: as_string(it.get("media_id")),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `GET queues/{id}/items`, every page: the queue's order as the server
/// holds it.
pub async fn queue_items(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    queue: &CloudQueue,
) -> Result<Vec<QueueItem>> {
    let url = format!("{QUEUE_API}/queues/{}/items", queue.id);
    let mut items = Vec::new();
    for _ in 0..20 {
        let resp = http
            .get(&url)
            .query(&queue_params(country))
            .query(&[("limit", "100"), ("offset", &items.len().to_string())])
            .bearer_auth(token)
            .send()
            .await?;
        let v = expect_ok(resp, "GET connectqueue queue items").await?;
        let page = parse_items(&v);
        let total = v.get("total").and_then(Value::as_u64).map(|t| t as usize);
        let empty = page.is_empty();
        items.extend(page);
        if empty || total.is_none_or(|t| items.len() >= t) {
            break;
        }
    }
    Ok(items)
}

/// The queue's current `ETag`, from `GET queues/{id}`.
async fn fetch_etag(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    id: &str,
) -> Result<Option<String>> {
    let resp = http
        .get(format!("{QUEUE_API}/queues/{id}"))
        .query(&queue_params(country))
        .bearer_auth(token)
        .send()
        .await?;
    let etag = etag_of(&resp);
    expect_ok(resp, "GET connectqueue queue").await?;
    Ok(etag)
}

/// What a queue write did, for the log.
pub struct Written {
    pub status: u16,
    /// The response carried the next `ETag` (otherwise it was read back with
    /// a `GET`).
    pub etag_in_response: bool,
}

/// Sends a queue write with `If-Match: <last ETag>` and keeps the `ETag` it
/// returns for the next one. A `412` (stale ETag) is reported as such.
async fn write(
    req: reqwest::RequestBuilder,
    http: &reqwest::Client,
    token: &str,
    country: &str,
    queue: &mut CloudQueue,
    what: &str,
) -> Result<Written> {
    let mut req = req.query(&queue_params(country)).bearer_auth(token);
    if let Some(etag) = &queue.etag {
        req = req.header(reqwest::header::IF_MATCH, etag);
    }
    let resp = req.send().await?;
    let status = resp.status();
    if status == reqwest::StatusCode::PRECONDITION_FAILED {
        let text = resp.text().await.unwrap_or_default();
        let snippet: String = text.chars().take(300).collect();
        bail!("{what} -> HTTP 412 (stale ETag; If-Match was rejected): {snippet}");
    }
    let etag = etag_of(&resp);
    expect_ok(resp, what).await?;
    let etag_in_response = etag.is_some();
    queue.etag = match etag {
        Some(e) => Some(e),
        None => fetch_etag(http, token, country, &queue.id).await?,
    };
    Ok(Written {
        status: status.as_u16(),
        etag_in_response,
    })
}

/// `PUT queues/{id}/items {item_id?, items, mode}`: `mode` is `append`
/// (after `item_id`, or at the end) or `prepend` (before it, or at the start).
#[allow(clippy::too_many_arguments)]
pub async fn add_items(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    queue: &mut CloudQueue,
    item_id: Option<&str>,
    tracks: &[(usize, &Track)],
    mode: &str,
) -> Result<Written> {
    let mut body = json!({
        "items": tracks.iter().map(|(order, t)| new_item(t, *order)).collect::<Vec<_>>(),
        "mode": mode,
    });
    if let Some(id) = item_id {
        body["item_id"] = json!(id);
    }
    let req = http
        .put(format!("{QUEUE_API}/queues/{}/items", queue.id))
        .json(&body);
    write(req, http, token, country, queue, "PUT connectqueue items").await
}

/// `PATCH queues/{id}/items {after, ids}`: moves `ids` after `after`.
pub async fn move_items(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    queue: &mut CloudQueue,
    after: &str,
    ids: &[&str],
) -> Result<Written> {
    let req = http
        .patch(format!("{QUEUE_API}/queues/{}/items", queue.id))
        .json(&json!({"after": after, "ids": ids}));
    write(req, http, token, country, queue, "PATCH connectqueue items").await
}

/// `DELETE queues/{id}/items/{uid}`.
pub async fn remove_item(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    queue: &mut CloudQueue,
    uid: &str,
) -> Result<Written> {
    let req = http.delete(format!("{QUEUE_API}/queues/{}/items/{uid}", queue.id));
    write(req, http, token, country, queue, "DELETE connectqueue item").await
}

/// `GET` the queue for its ETag, then `DELETE` it with `If-Match`.
pub async fn delete_queue(
    http: &reqwest::Client,
    token: &str,
    country: &str,
    id: &str,
) -> Result<()> {
    let url = format!("{QUEUE_API}/queues/{id}");
    let resp = http
        .get(&url)
        .query(&queue_params(country))
        .bearer_auth(token)
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(());
    }
    let etag = resp
        .headers()
        .get(reqwest::header::ETAG)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    expect_ok(resp, "GET connectqueue queue").await?;
    let mut req = http
        .delete(&url)
        .query(&queue_params(country))
        .bearer_auth(token);
    if let Some(etag) = etag {
        req = req.header(reqwest::header::IF_MATCH, etag);
    }
    let resp = req.send().await?;
    if resp.status().is_success() || resp.status() == reqwest::StatusCode::NOT_FOUND {
        Ok(())
    } else {
        expect_ok(resp, "DELETE connectqueue queue")
            .await
            .map(|_| ())
    }
}

async fn expect_ok(resp: reqwest::Response, what: &str) -> Result<Value> {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let snippet: String = text.chars().take(300).collect();
        bail!("{what} -> HTTP {status}: {snippet}");
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).with_context(|| format!("{what}: response is not JSON"))
}
