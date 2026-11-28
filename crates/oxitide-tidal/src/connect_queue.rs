//! TIDAL Connect's cloud queue (`https://connectqueue.tidal.com/v1`): the
//! queue a Connect device plays from (spec `2026-11-25-oxitide-tidal-connect-design.md`
//! §4, §5.3; shapes from the spike note §4).
//!
//! Every call goes through [`TidalClient`]: Bearer auth, refresh-on-401, GET
//! retries, writes resent only when the connection never opened. Each call
//! sends `countryCode`, `locale` and `deviceType` as TIDAL's own controller
//! does. Writes carry the queue's ETag in `If-Match` and answer the next one;
//! a stale ETag is [`Error::QueueStale`] (the caller re-creates the queue),
//! and a route TIDAL no longer serves is [`Error::ConnectChanged`].
//!
//! Nothing here logs queue ids, item ids or response bodies (spec §5.7).

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::client::TidalClient;
use crate::error::{Error, Result};

/// The most items one request may carry; TIDAL's controller pages the rest.
pub const MAX_ITEMS_PER_REQUEST: usize = 100;

/// Query values TIDAL's desktop controller sends (the spike's probe used the same).
const LOCALE: &str = "en_US";
const DEVICE_TYPE: &str = "DESKTOP";

/// A queue's version, as the `ETag` header returned it; sent back verbatim
/// in `If-Match` on the next write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ETag(String);

impl ETag {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The queue's repeat mode; the device follows it at a track end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

/// Where `append` puts its items relative to `after` (or the queue's end /
/// start when `after` is `None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InsertMode {
    Append,
    Prepend,
}

/// A track to add to a cloud queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewQueueItem {
    /// The TIDAL track id.
    pub media_id: String,
    pub properties: NewItemProperties,
}

/// A new item's `properties`; the API takes every value as a string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItemProperties {
    pub active: bool,
    /// The item's index before any shuffle.
    pub original_order: u32,
    /// The album or playlist id the track was queued from.
    pub source_id: String,
    /// `ALBUM`, `PLAYLIST`, … as TIDAL names the source.
    pub source_type: String,
}

impl NewQueueItem {
    pub fn track(media_id: impl Into<String>, properties: NewItemProperties) -> Self {
        Self {
            media_id: media_id.into(),
            properties,
        }
    }
}

impl Serialize for NewQueueItem {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            media_id: &'a str,
            #[serde(rename = "type")]
            item_type: &'static str,
            properties: WireProperties<'a>,
        }
        #[derive(Serialize)]
        struct WireProperties<'a> {
            active: &'static str,
            original_order: String,
            source_id: &'a str,
            source_type: &'a str,
        }
        let p = &self.properties;
        Wire {
            media_id: &self.media_id,
            item_type: "track",
            properties: WireProperties {
                active: if p.active { "true" } else { "false" },
                original_order: p.original_order.to_string(),
                source_id: &p.source_id,
                source_type: &p.source_type,
            },
        }
        .serialize(serializer)
    }
}

/// A cloud queue as the server returns it. Unknown fields are ignored.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CloudQueue {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub items: Vec<CloudQueueItem>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub properties: QueueProperties,
    #[serde(default, deserialize_with = "null_as_default")]
    pub repeat_mode: RepeatMode,
    #[serde(default, deserialize_with = "null_as_default")]
    pub shuffled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct QueueProperties {
    /// The current item's index.
    #[serde(default, deserialize_with = "opt_u64")]
    pub position: Option<u64>,
}

/// One queue item: `id` is the queue's own item id (what the device reports
/// and `move_items` / `remove_item` take), `media_id` the track id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CloudQueueItem {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub media_id: String,
    #[serde(rename = "type", default, deserialize_with = "opt_text")]
    pub item_type: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub properties: ItemProperties,
}

/// An item's `properties`, as the server echoes them (strings).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ItemProperties {
    #[serde(default, deserialize_with = "opt_text")]
    pub active: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub original_order: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub source_id: Option<String>,
    #[serde(default, deserialize_with = "opt_text")]
    pub source_type: Option<String>,
}

/// One window of `GET queues/{id}/items`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CloudQueueItemsPage {
    #[serde(default, deserialize_with = "null_as_default")]
    pub items: Vec<CloudQueueItem>,
    /// Items in the whole queue.
    #[serde(default, deserialize_with = "opt_u64")]
    pub total: Option<u64>,
}

/// The cloud-queue calls, on a clone of the client (cheap: its state is
/// shared), so a long-lived cast task can own one.
#[derive(Clone)]
pub struct ConnectQueues {
    client: TidalClient,
}

impl TidalClient {
    /// The TIDAL Connect cloud-queue API on this client's session.
    pub fn connect_queues(&self) -> ConnectQueues {
        ConnectQueues {
            client: self.clone(),
        }
    }
}

impl ConnectQueues {
    /// `POST queues` with the first [`MAX_ITEMS_PER_REQUEST`] items; the rest
    /// follow as `PUT items` appends of the same size, each sent with the
    /// ETag the previous write returned. `position` is the current item's
    /// index; the queue is always pushed unshuffled (spec §5.3). Returns the
    /// queue with every item and the last write's ETag. When an append's
    /// answer does not list the items it added, the items are paged in.
    pub async fn create(
        &self,
        items: &[NewQueueItem],
        position: u64,
        repeat: RepeatMode,
    ) -> Result<(CloudQueue, ETag)> {
        let (head, rest) = items.split_at(items.len().min(MAX_ITEMS_PER_REQUEST));
        let body = json!({
            "items": head,
            "properties": { "position": position },
            "repeat_mode": repeat,
            "shuffled": false,
        });
        let resp = self
            .write(reqwest::Method::POST, "queues", Some(&body), None)
            .await?;
        let mut etag = etag_of(&resp)?;
        let mut queue: CloudQueue = decode(resp).await?;
        for chunk in rest.chunks(MAX_ITEMS_PER_REQUEST) {
            let (added, next) = self
                .put_items(&queue.id, &etag, None, chunk, InsertMode::Append)
                .await?;
            queue.items.extend(added);
            etag = next;
        }
        if !rest.is_empty() && queue.items.len() != items.len() {
            queue.items = self.all_items(&queue.id).await?;
        }
        Ok((queue, etag))
    }

    /// `GET queues/{id}` and its current ETag.
    pub async fn get(&self, id: &str) -> Result<(CloudQueue, ETag)> {
        let path = format!("queues/{}", segment(id));
        let resp = self.read(&path, &[]).await?;
        let etag = etag_of(&resp)?;
        Ok((decode(resp).await?, etag))
    }

    /// One window of the queue's items (`GET queues/{id}/items`), with the
    /// queue's `total`.
    pub async fn items(&self, id: &str, offset: u64, limit: u32) -> Result<CloudQueueItemsPage> {
        let path = format!("queues/{}/items", segment(id));
        let window = [("offset", offset.to_string()), ("limit", limit.to_string())];
        decode(self.read(&path, &window).await?).await
    }

    /// `PUT queues/{id}/items`: at most [`MAX_ITEMS_PER_REQUEST`] items
    /// (more is refused before anything is sent; page them), placed by `mode`
    /// relative to the item `after` (`item_id`). Returns the items the answer
    /// lists (it may list none) and the new ETag.
    pub async fn append(
        &self,
        id: &str,
        etag: &ETag,
        after: Option<&str>,
        items: &[NewQueueItem],
        mode: InsertMode,
    ) -> Result<(Vec<CloudQueueItem>, ETag)> {
        if items.len() > MAX_ITEMS_PER_REQUEST {
            return Err(Error::Api {
                status: 413,
                message: format!(
                    "at most {MAX_ITEMS_PER_REQUEST} connect queue items per request, got {}",
                    items.len()
                ),
            });
        }
        self.put_items(id, etag, after, items, mode).await
    }

    /// `PATCH queues/{id}/items {after, ids}`: move the items `ids` to
    /// follow the item `after` (`None`: to the front). Returns the new ETag.
    pub async fn move_items(
        &self,
        id: &str,
        etag: &ETag,
        after: Option<&str>,
        ids: &[String],
    ) -> Result<ETag> {
        let path = format!("queues/{}/items", segment(id));
        let body = json!({ "after": after, "ids": ids });
        let resp = self
            .write(reqwest::Method::PATCH, &path, Some(&body), Some(etag))
            .await?;
        etag_of(&resp)
    }

    /// `DELETE queues/{id}/items/{uid}`. Returns the new ETag.
    pub async fn remove_item(&self, id: &str, etag: &ETag, uid: &str) -> Result<ETag> {
        let path = format!("queues/{}/items/{}", segment(id), segment(uid));
        let resp = self
            .write(reqwest::Method::DELETE, &path, None, Some(etag))
            .await?;
        etag_of(&resp)
    }

    /// `DELETE queues/{id}`; the server requires `If-Match`. A queue already
    /// gone is `Error::NotFound`.
    pub async fn delete(&self, id: &str, etag: &ETag) -> Result<()> {
        let path = format!("queues/{}", segment(id));
        self.write(reqwest::Method::DELETE, &path, None, Some(etag))
            .await
            .map(|_| ())
    }

    async fn put_items(
        &self,
        id: &str,
        etag: &ETag,
        after: Option<&str>,
        items: &[NewQueueItem],
        mode: InsertMode,
    ) -> Result<(Vec<CloudQueueItem>, ETag)> {
        let path = format!("queues/{}/items", segment(id));
        let mut body = json!({ "items": items, "mode": mode });
        if let Some(after) = after {
            body["item_id"] = Value::String(after.to_string());
        }
        let resp = self
            .write(reqwest::Method::PUT, &path, Some(&body), Some(etag))
            .await?;
        let next = etag_of(&resp)?;
        Ok((listed_items(resp).await?, next))
    }

    /// Every item, in pages of [`MAX_ITEMS_PER_REQUEST`].
    async fn all_items(&self, id: &str) -> Result<Vec<CloudQueueItem>> {
        let limit = MAX_ITEMS_PER_REQUEST as u32;
        let mut all = Vec::new();
        let mut offset = 0u64;
        loop {
            let page = self.items(id, offset, limit).await?;
            let received = page.items.len();
            all.extend(page.items);
            offset += u64::from(limit);
            let done = match page.total {
                Some(total) => offset >= total,
                None => received < MAX_ITEMS_PER_REQUEST,
            };
            if received == 0 || done {
                return Ok(all);
            }
        }
    }

    fn params(&self) -> Vec<(&'static str, String)> {
        vec![
            ("countryCode", self.client.session().country_code.clone()),
            ("locale", LOCALE.to_string()),
            ("deviceType", DEVICE_TYPE.to_string()),
        ]
    }

    async fn read(
        &self,
        path: &str,
        extra: &[(&'static str, String)],
    ) -> Result<reqwest::Response> {
        let mut params = self.params();
        params.extend(extra.iter().cloned());
        let resp = self.client.connect_queue_get(path, &params).await?;
        check_status(resp).await
    }

    async fn write(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<&Value>,
        etag: Option<&ETag>,
    ) -> Result<reqwest::Response> {
        let resp = self
            .client
            .connect_queue_write(method, path, &self.params(), body, etag.map(ETag::as_str))
            .await?;
        check_status(resp).await
    }
}

/// The cloud queue's own statuses first, then the client's usual mapping.
/// A `404` whose body names a missing resource (`queue_not_found`, …) is a
/// queue or item that is gone; any other `404`, and every `410`, is the API
/// itself gone (spec §5.7, the `cloud-queue-v2` row).
async fn check_status(resp: reqwest::Response) -> Result<reqwest::Response> {
    match resp.status().as_u16() {
        412 => Err(Error::QueueStale),
        410 => Err(Error::ConnectChanged { status: 410 }),
        404 => {
            let body = resp.text().await.unwrap_or_default();
            if body.contains("_not_found") {
                Err(Error::NotFound("connect queue or item".into()))
            } else {
                Err(Error::ConnectChanged { status: 404 })
            }
        }
        _ => TidalClient::decode_status(resp).await,
    }
}

/// The response's `ETag`, which every queue answer must carry: without it
/// the next write cannot be sent.
fn etag_of(resp: &reqwest::Response) -> Result<ETag> {
    resp.headers()
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .map(ETag::new)
        .ok_or_else(|| Error::Api {
            status: resp.status().as_u16(),
            message: "connect queue answered without an ETag".into(),
        })
}

/// Decode a JSON body. Unlike `client::decode_json` this never logs the URL,
/// which carries queue ids.
async fn decode<T: serde::de::DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let body = resp.bytes().await?;
    serde_json::from_slice(&body).map_err(|e| {
        tracing::warn!(
            %status,
            bytes = body.len(),
            "connect queue response did not match its expected shape: {e}"
        );
        Error::Json(e)
    })
}

/// The items an append's answer lists: `{items: […]}` (the queue or a page),
/// a bare array, or nothing (an empty or other body).
async fn listed_items(resp: reqwest::Response) -> Result<Vec<CloudQueueItem>> {
    let body = resp.bytes().await?;
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_slice(&body)?;
    let items = match value {
        Value::Array(items) => Value::Array(items),
        Value::Object(mut fields) => match fields.remove("items") {
            Some(items @ Value::Array(_)) => items,
            _ => return Ok(Vec::new()),
        },
        _ => return Ok(Vec::new()),
    };
    Ok(serde_json::from_value(items)?)
}

/// Percent-encode an id for use as one path segment.
fn segment(id: &str) -> String {
    let mut out = String::with_capacity(id.len());
    for byte in id.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// A string, number or boolean as text; null and others as `None`.
fn as_text(value: Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn text<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    as_text(Value::deserialize(d)?)
        .ok_or_else(|| serde::de::Error::custom("expected a string or number id"))
}

fn opt_text<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<String>, D::Error> {
    Ok(as_text(Value::deserialize(d)?))
}

fn opt_u64<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<u64>, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    })
}

fn null_as_default<'de, D, T>(d: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::SessionInfo;
    use crate::token_store::{MemoryStore, TokenSet, TokenStore};
    use std::sync::Arc;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    const BASE: &str = "/connectqueue/v1";

    fn client(server: &MockServer) -> (TidalClient, Arc<MemoryStore>) {
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            SessionInfo {
                session_id: "s".into(),
                country_code: "GR".into(),
                user_id: 1,
            },
            TokenSet {
                access_token: "old".into(),
                refresh_token: Some("rt".into()),
                token_type: "Bearer".into(),
                expires_at: None,
            },
            store.clone(),
        );
        (client, store)
    }

    fn new_item(n: usize) -> NewQueueItem {
        NewQueueItem::track(
            format!("{}", 1000 + n),
            NewItemProperties {
                active: false,
                original_order: n as u32,
                source_id: "77".into(),
                source_type: "ALBUM".into(),
            },
        )
    }

    fn items_json(range: std::ops::Range<usize>) -> Vec<Value> {
        range
            .map(|n| {
                json!({
                    "id": format!("i{n}"), "media_id": format!("{}", 1000 + n), "type": "track",
                    "properties": {"active": "false", "original_order": n.to_string(),
                                   "source_id": "77", "source_type": "ALBUM"}
                })
            })
            .collect()
    }

    fn body_items(req: &Request) -> Vec<Value> {
        let body: Value = serde_json::from_slice(&req.body).unwrap();
        body["items"].as_array().cloned().unwrap_or_default()
    }

    fn if_match(req: &Request) -> Option<String> {
        req.headers
            .get("if-match")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    fn standard_query() -> impl wiremock::Match {
        struct Q;
        impl wiremock::Match for Q {
            fn matches(&self, req: &Request) -> bool {
                let pairs: Vec<(String, String)> = req.url.query_pairs().into_owned().collect();
                let has = |k: &str, v: &str| pairs.iter().any(|(pk, pv)| pk == k && pv == v);
                has("countryCode", "GR") && has("locale", "en_US") && has("deviceType", "DESKTOP")
            }
        }
        Q
    }

    #[test]
    fn a_new_item_serializes_as_tidals_controller_sends_it() {
        assert_eq!(
            serde_json::to_value(new_item(3)).unwrap(),
            json!({"media_id": "1003", "type": "track", "properties": {
                "active": "false", "original_order": "3", "source_id": "77", "source_type": "ALBUM"}})
        );
    }

    #[test]
    fn responses_tolerate_numbers_nulls_and_unknown_fields() {
        let queue: CloudQueue = serde_json::from_value(json!({
            "id": "q1", "items": [{"id": 5, "media_id": 1234, "type": "track",
                                   "properties": {"active": false, "original_order": 0}, "extra": 1}],
            "properties": {"position": "2"}, "repeat_mode": "one", "shuffled": null, "new_field": {}
        }))
        .unwrap();
        assert_eq!(queue.items[0].id, "5");
        assert_eq!(queue.items[0].media_id, "1234");
        assert_eq!(queue.items[0].properties.active.as_deref(), Some("false"));
        assert_eq!(queue.properties.position, Some(2));
        assert_eq!(queue.repeat_mode, RepeatMode::One);
        assert!(!queue.shuffled);
    }

    #[tokio::test]
    async fn create_with_one_item_posts_the_controllers_body() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .and(standard_query())
            .and(header("authorization", "Bearer old"))
            .and(body_partial_json(json!({
                "items": [{"media_id": "1000", "type": "track",
                           "properties": {"active": "false", "original_order": "0",
                                          "source_id": "77", "source_type": "ALBUM"}}],
                "properties": {"position": 0}, "repeat_mode": "all", "shuffled": false
            })))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("etag", "\"e1\"")
                    .set_body_json(json!({
                        "id": "q1", "items": items_json(0..1),
                        "properties": {"position": 0}, "repeat_mode": "all", "shuffled": false
                    })),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let (queue, etag) = client
            .connect_queues()
            .create(&[new_item(0)], 0, RepeatMode::All)
            .await
            .unwrap();
        assert_eq!(queue.id, "q1");
        assert_eq!(queue.items.len(), 1);
        assert_eq!(queue.items[0].id, "i0");
        assert_eq!(queue.repeat_mode, RepeatMode::All);
        assert_eq!(etag.as_str(), "\"e1\"");
    }

    #[tokio::test]
    async fn create_with_250_items_posts_100_then_appends_two_pages_chaining_etags() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .and(standard_query())
            .respond_with(|req: &Request| {
                assert_eq!(body_items(req).len(), 100);
                ResponseTemplate::new(201)
                    .insert_header("etag", "\"e1\"")
                    .set_body_json(json!({"id": "q1", "items": items_json(0..100)}))
            })
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .and(standard_query())
            .and(body_partial_json(json!({"mode": "append"})))
            .respond_with(|req: &Request| {
                let sent = body_items(req);
                let first: usize = sent[0]["properties"]["original_order"]
                    .as_str()
                    .unwrap()
                    .parse()
                    .unwrap();
                let body: Value = serde_json::from_slice(&req.body).unwrap();
                assert!(body.get("item_id").is_none(), "an end append names no item");
                let (expected_etag, next) = match first {
                    100 => ("\"e1\"", "\"e2\""),
                    200 => ("\"e2\"", "\"e3\""),
                    other => panic!("unexpected page at {other}"),
                };
                assert_eq!(if_match(req).as_deref(), Some(expected_etag));
                ResponseTemplate::new(200)
                    .insert_header("etag", next)
                    .set_body_json(json!({"items": items_json(first..first + sent.len())}))
            })
            .expect(2)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let items: Vec<_> = (0..250).map(new_item).collect();
        let (queue, etag) = client
            .connect_queues()
            .create(&items, 5, RepeatMode::Off)
            .await
            .unwrap();
        assert_eq!(etag.as_str(), "\"e3\"");
        assert_eq!(queue.items.len(), 250);
        let ids: Vec<_> = queue.items.iter().map(|i| i.id.clone()).collect();
        assert_eq!(ids, (0..250).map(|n| format!("i{n}")).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn create_pages_the_items_in_when_an_append_does_not_list_them() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("etag", "\"e1\"")
                    .set_body_json(json!({"id": "q1", "items": items_json(0..100)})),
            )
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .and(header("if-match", "\"e1\""))
            .respond_with(ResponseTemplate::new(204).insert_header("etag", "\"e2\""))
            .expect(1)
            .mount(&server)
            .await;
        for (offset, range) in [(0, 0..100), (100, 100..150)] {
            Mock::given(method("GET"))
                .and(path(format!("{BASE}/queues/q1/items")))
                .and(standard_query())
                .and(query_param("offset", offset.to_string()))
                .and(query_param("limit", "100"))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"items": items_json(range), "total": 150})),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let (client, _) = client(&server);
        let items: Vec<_> = (0..150).map(new_item).collect();
        let (queue, etag) = client
            .connect_queues()
            .create(&items, 0, RepeatMode::Off)
            .await
            .unwrap();
        assert_eq!(etag.as_str(), "\"e2\"");
        assert_eq!(queue.items.len(), 150);
        assert_eq!(queue.items[149].id, "i149");
    }

    #[tokio::test]
    async fn items_pages_with_offset_limit_and_total() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .and(standard_query())
            .and(query_param("offset", "50"))
            .and(query_param("limit", "50"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({"items": items_json(50..60), "total": 60, "offset": 50})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let page = client.connect_queues().items("q1", 50, 50).await.unwrap();
        assert_eq!(page.total, Some(60));
        assert_eq!(page.items.len(), 10);
        assert_eq!(page.items[0].id, "i50");
    }

    #[tokio::test]
    async fn get_returns_the_queue_and_its_etag() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/queues/q1")))
            .and(standard_query())
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"e7\"")
                    .set_body_json(json!({"id": "q1", "items": items_json(0..2),
                                          "properties": {"position": 1}, "repeat_mode": "off"})),
            )
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let (queue, etag) = client.connect_queues().get("q1").await.unwrap();
        assert_eq!(queue.properties.position, Some(1));
        assert_eq!(queue.items.len(), 2);
        assert_eq!(etag.as_str(), "\"e7\"");
    }

    #[tokio::test]
    async fn append_and_prepend_name_the_anchor_item_and_send_if_match() {
        let server = MockServer::start().await;
        for (mode, anchor, next) in [("append", "i1", "\"e2\""), ("prepend", "i0", "\"e3\"")] {
            Mock::given(method("PUT"))
                .and(path(format!("{BASE}/queues/q1/items")))
                .and(standard_query())
                .and(header(
                    "if-match",
                    if mode == "append" { "\"e1\"" } else { "\"e2\"" },
                ))
                .and(body_partial_json(json!({"mode": mode, "item_id": anchor,
                                              "items": [{"media_id": "1009"}]})))
                .respond_with(
                    ResponseTemplate::new(200)
                        .insert_header("etag", next)
                        .set_body_json(json!({"items": items_json(9..10)})),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let (client, _) = client(&server);
        let queues = client.connect_queues();
        let (added, e2) = queues
            .append(
                "q1",
                &ETag::new("\"e1\""),
                Some("i1"),
                &[new_item(9)],
                InsertMode::Append,
            )
            .await
            .unwrap();
        assert_eq!(added[0].id, "i9");
        assert_eq!(e2.as_str(), "\"e2\"");
        let (_, e3) = queues
            .append("q1", &e2, Some("i0"), &[new_item(9)], InsertMode::Prepend)
            .await
            .unwrap();
        assert_eq!(e3.as_str(), "\"e3\"");
    }

    #[tokio::test]
    async fn append_refuses_more_than_a_page_without_sending() {
        let server = MockServer::start().await;
        let (client, _) = client(&server);
        let items: Vec<_> = (0..101).map(new_item).collect();
        let err = client
            .connect_queues()
            .append("q1", &ETag::new("e"), None, &items, InsertMode::Append)
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Api { status: 413, .. }), "got {err:?}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn move_items_patches_after_and_ids() {
        let server = MockServer::start().await;
        Mock::given(method("PATCH"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .and(standard_query())
            .and(header("if-match", "\"e1\""))
            .and(body_partial_json(
                json!({"after": "i4", "ids": ["i1", "i2"]}),
            ))
            .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"e2\""))
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let etag = client
            .connect_queues()
            .move_items(
                "q1",
                &ETag::new("\"e1\""),
                Some("i4"),
                &["i1".into(), "i2".into()],
            )
            .await
            .unwrap();
        assert_eq!(etag.as_str(), "\"e2\"");
    }

    #[tokio::test]
    async fn remove_item_deletes_the_item_with_if_match() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/queues/q1/items/i3")))
            .and(standard_query())
            .and(header("if-match", "\"e1\""))
            .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"e2\""))
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let etag = client
            .connect_queues()
            .remove_item("q1", &ETag::new("\"e1\""), "i3")
            .await
            .unwrap();
        assert_eq!(etag.as_str(), "\"e2\"");
    }

    #[tokio::test]
    async fn delete_sends_if_match_and_accepts_no_content() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/queues/q1")))
            .and(standard_query())
            .and(header("if-match", "\"e5\""))
            .respond_with(ResponseTemplate::new(204))
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        client
            .connect_queues()
            .delete("q1", &ETag::new("\"e5\""))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn a_412_is_a_stale_queue() {
        let server = MockServer::start().await;
        Mock::given(method("PATCH"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .respond_with(ResponseTemplate::new(412))
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let err = client
            .connect_queues()
            .move_items("q1", &ETag::new("\"old\""), None, &["i1".into()])
            .await
            .unwrap_err();
        assert!(matches!(err, Error::QueueStale), "got {err:?}");
    }

    #[tokio::test]
    async fn a_missing_queue_is_not_found_but_a_missing_route_is_connect_changed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/queues/gone")))
            .respond_with(
                ResponseTemplate::new(404)
                    .set_body_json(json!({"status": 404, "error": "queue_not_found"})),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .respond_with(ResponseTemplate::new(404).set_body_string("Not Found"))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("{BASE}/queues/q1/items")))
            .respond_with(ResponseTemplate::new(410))
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let queues = client.connect_queues();
        let err = queues.get("gone").await.unwrap_err();
        match &err {
            Error::NotFound(what) => assert!(!what.contains("gone"), "no queue id in errors"),
            other => panic!("expected NotFound, got {other:?}"),
        }
        let err = queues
            .create(&[new_item(0)], 0, RepeatMode::Off)
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::ConnectChanged { status: 404 }),
            "got {err:?}"
        );
        let err = queues.items("q1", 0, 50).await.unwrap_err();
        assert!(
            matches!(err, Error::ConnectChanged { status: 410 }),
            "got {err:?}"
        );
    }

    #[tokio::test]
    async fn a_write_without_an_etag_is_an_error() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/queues/q1/items/i1")))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        let err = client
            .connect_queues()
            .remove_item("q1", &ETag::new("\"e1\""), "i1")
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Api { status: 200, .. }), "got {err:?}");
    }

    #[tokio::test]
    async fn a_401_is_refreshed_once_and_the_write_resent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!("{BASE}/queues")))
            .and(header("authorization", "Bearer new"))
            .and(standard_query())
            .respond_with(
                ResponseTemplate::new(201)
                    .insert_header("etag", "\"e1\"")
                    .set_body_json(json!({"id": "q1", "items": items_json(0..1)})),
            )
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .expect(1)
            .mount(&server)
            .await;
        let (client, store) = client(&server);
        let changes = client.token_changes();
        let (queue, _) = client
            .connect_queues()
            .create(&[new_item(0)], 0, RepeatMode::Off)
            .await
            .unwrap();
        assert_eq!(queue.id, "q1");
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
        assert_eq!(*changes.borrow(), 1);
    }

    #[tokio::test]
    async fn ids_are_percent_encoded_as_one_path_segment() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path(format!("{BASE}/queues/a%2Fb/items/c%3Fd")))
            .respond_with(ResponseTemplate::new(200).insert_header("etag", "\"e2\""))
            .expect(1)
            .mount(&server)
            .await;
        let (client, _) = client(&server);
        client
            .connect_queues()
            .remove_item("a/b", &ETag::new("\"e1\""), "c?d")
            .await
            .unwrap();
    }
}
