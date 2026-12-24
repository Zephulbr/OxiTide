use std::sync::{Arc, RwLock};
use std::time::Duration;

use serde::de::DeserializeOwned;
use tokio::sync::{watch, Mutex};

use crate::auth::{self, SessionInfo};
use crate::error::{display_chain, is_tls, is_transport, Error, Result};
use crate::models::ItemPage;
use crate::token_store::{AccessToken, TokenSet, TokenStore};

/// Default page size used when transparently walking paginated endpoints.
pub const DEFAULT_PAGE_SIZE: u32 = 100;

/// Windows of a paginated walk in flight at once once the total is known
/// (the UI pager uses the same bound against the same API).
pub const PAGE_CONCURRENCY: usize = 4;

/// A paginated walk with at least this many windows after the first is logged
/// before it starts, so a walk that never ends still shows TIDAL's total
/// (issue #10).
const LONG_WALK_WINDOWS: u32 = 10;

/// A walk with a known total stops after this many empty windows in a row
/// (1,000 rows at the usual 100 a window). A run of unavailable rows empties
/// a window or two (issue #4: 248 of 3,119, some runs past 100); a total far
/// above the list empties every window after it, and was read to the end,
/// one silent request after another (issue #10).
const MAX_EMPTY_RUN: u32 = 10;

/// `path` with every segment that holds a digit masked
/// (`users/*/favorites/artists`): logs are pasted into public issues, and
/// account and playlist ids do not belong there.
fn log_path(path: &str) -> String {
    path.trim_matches('/')
        .split('/')
        .map(|segment| {
            if segment.chars().any(|c| c.is_ascii_digit()) {
                "*"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Attempts for one GET when the network fails before a response arrives or
/// a gateway answers 502/503/504. GETs are idempotent, so this is safe.
const GET_ATTEMPTS: u32 = 3;

/// Attempts for one GET whose secure connection fails (`Error::Tls`). The
/// #10 reporter's interference comes and goes: on 1.1.8 a GET that failed
/// with `InvalidContentType` went through on its retry, and 1.1.9's
/// fail-at-once turned those into errors. One quick retry keeps both: a
/// passing glitch is absorbed, a network that always tampers still fails
/// fast with the clear message. Writes are not retried.
const TLS_GET_ATTEMPTS: u32 = 2;

/// The HTTP client for TIDAL API calls.
///
/// Playback leaves the API idle for a whole track, and routers/NATs and
/// TIDAL's edge silently drop idle keep-alive connections; reusing one fails
/// with "error sending request". Idle sockets are therefore retired after
/// 30 s, TCP keepalive holds NAT entries open for the ones in use, and every
/// request has a deadline so a dead socket cannot stall the stream resolver.
pub fn http_client() -> reqwest::Client {
    build_client(|builder| {
        builder
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .pool_idle_timeout(Duration::from_secs(30))
            .tcp_keepalive(Duration::from_secs(30))
    })
}

/// Build a client from `configure`. It trusts the bundled roots and the OS
/// certificate store (workspace `Cargo.toml`, issue #10). reqwest refuses
/// to build when the OS store holds certificates but none it can parse;
/// the client is then built on the bundled roots alone, and that is
/// logged. Never panics where the plain build would not.
pub fn build_client(
    configure: impl Fn(reqwest::ClientBuilder) -> reqwest::ClientBuilder,
) -> reqwest::Client {
    match configure(reqwest::Client::builder()).build() {
        Ok(client) => client,
        Err(e) => {
            tracing::warn!(
                "the system certificate store could not be used ({}); \
                 trusting the bundled roots only",
                display_chain(&e)
            );
            configure(reqwest::Client::builder())
                .tls_built_in_native_certs(false)
                .build()
                .unwrap_or_else(|_| {
                    reqwest::Client::builder()
                        .tls_built_in_native_certs(false)
                        .build()
                        .expect("an HTTP client with the bundled roots")
                })
        }
    }
}

/// Wait before GET attempt `attempt + 1`: 250 ms, then 750 ms.
fn get_backoff(attempt: u32) -> Duration {
    Duration::from_millis(250 * 3u64.pow(attempt.saturating_sub(1)))
}

/// Decode a JSON response body, keeping serde's field/line detail on failure.
/// reqwest's own decode error only says "error decoding response body", which
/// makes a response/DTO mismatch impossible to diagnose. Never logs the body:
/// token endpoints pass through here.
pub(crate) async fn decode_json<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let url = resp.url().clone();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_string();
    let body = resp.bytes().await?;
    serde_json::from_slice(&body).map_err(|e| {
        tracing::warn!(
            %status,
            %url,
            %content_type,
            bytes = body.len(),
            "TIDAL response did not match its expected shape: {e}"
        );
        Error::Json(e)
    })
}

/// The JSON:API media type the OpenAPI host requires on request bodies.
const JSON_API: &str = "application/vnd.api+json";

/// The v2 page endpoints the web player reads (`home/feed/static`,
/// `home/pages/…`, `artist/{id}`) answer 400 (subStatus 1002) without an
/// `x-tidal-client-version` header; any version string passes. Only the
/// paths in [`WEB_PAGE_PATHS`] send it.
pub(crate) const WEB_CLIENT_VERSION: &str = "2026.11.24";

/// The v2 path prefixes that need [`WEB_CLIENT_VERSION`]. `artist/` is the
/// web player's artist page (singular; v2 has no `artists/` resource).
const WEB_PAGE_PATHS: [&str; 2] = ["home/", "artist/"];

/// A write's request body.
#[derive(Clone, Copy)]
enum Body<'a> {
    Empty,
    Form(&'a [(&'a str, String)]),
    /// A JSON:API document and the `Idempotency-Key` every resend repeats.
    JsonApi(&'a serde_json::Value, &'a str),
    /// A plain `application/json` body (the Connect cloud queue).
    Json(&'a serde_json::Value),
}

/// A write's conditional header: playlist writes send their ETag in
/// `If-None-Match`, the Connect cloud queue in `If-Match`.
#[derive(Clone, Copy)]
enum Precondition<'a> {
    IfNoneMatch(&'a str),
    IfMatch(&'a str),
}

/// Whether a token expiring at `expires_at` (Unix seconds) is due for a
/// refresh `margin` ahead of `now`. An unknown expiry is always due.
fn refresh_due(expires_at: Option<i64>, margin: Duration, now: i64) -> bool {
    match expires_at {
        None => true,
        Some(at) => at.saturating_sub(now) <= i64::try_from(margin.as_secs()).unwrap_or(i64::MAX),
    }
}

/// A random version-4 UUID for the OpenAPI `Idempotency-Key` header.
fn idempotency_key() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS random source unavailable");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

#[derive(Clone)]
pub struct TidalClient {
    http: reqwest::Client,
    base_url: String,
    v2_base_url: String,
    openapi_base_url: String,
    connect_queue_base_url: String,
    token_url: String,
    session: SessionInfo,
    tokens: Arc<RwLock<TokenSet>>,
    store: Arc<dyn TokenStore>,
    refresh_lock: Arc<Mutex<()>>,
    /// Bumped by every successful refresh; see [`TidalClient::token_changes`].
    token_generation: Arc<watch::Sender<u64>>,
}

impl TidalClient {
    /// The same session, tokens and refresh lock on HTTP connections of its own.
    ///
    /// A connection runs on the Tokio runtime that opened it. When that runtime ends, the
    /// connection dies in the shared pool, and so does a request on it, whoever sent it; a write
    /// is not retried. So work on a runtime that ends before the app does (a cast) takes this.
    pub fn with_own_connections(&self) -> Self {
        Self {
            http: http_client(),
            ..self.clone()
        }
    }

    pub fn new(
        http: reqwest::Client,
        base_url: impl Into<String>,
        token_url: impl Into<String>,
        session: SessionInfo,
        tokens: TokenSet,
        store: Arc<dyn TokenStore>,
    ) -> Self {
        let base_url = base_url.into();
        let trimmed = base_url.trim_end_matches('/');
        let v2_base_url = match trimmed.strip_suffix("/v1") {
            Some(prefix) => format!("{prefix}/v2"),
            None => format!("{trimmed}/v2"),
        };
        // The public OpenAPI host (JSON:API). The internal v2 endpoint omits
        // playlist follower counts, and the official host accepts the same
        // session token. Tests get a sibling path so wiremock can serve it.
        let openapi_base_url = if trimmed == "https://api.tidal.com/v1" {
            "https://openapi.tidal.com/v2".to_string()
        } else {
            format!("{trimmed}/openapi/v2")
        };
        // TIDAL Connect's cloud queue (`connect_queue.rs`), on its own host;
        // tests get a sibling path as for the OpenAPI base.
        let connect_queue_base_url = if trimmed == "https://api.tidal.com/v1" {
            "https://connectqueue.tidal.com/v1".to_string()
        } else {
            format!("{trimmed}/connectqueue/v1")
        };
        Self {
            http,
            base_url,
            v2_base_url,
            openapi_base_url,
            connect_queue_base_url,
            token_url: token_url.into(),
            session,
            tokens: Arc::new(RwLock::new(tokens)),
            store,
            refresh_lock: Arc::new(Mutex::new(())),
            token_generation: Arc::new(watch::channel(0).0),
        }
    }

    pub fn session(&self) -> &SessionInfo {
        &self.session
    }

    fn bearer_token(&self) -> String {
        self.tokens.read().unwrap().access_token.clone()
    }

    /// The access token in use now, for TIDAL Connect's server infos (TC-D2:
    /// the device gets the access token only, never the refresh token).
    /// `None` when the client holds no token. Read it again after a
    /// [`token_changes`](Self::token_changes) bump; the value is redacted in
    /// `Debug` and only [`AccessToken::expose`] gives its text.
    pub fn access_token(&self) -> Option<AccessToken> {
        let tokens = self.tokens.read().unwrap();
        (!tokens.access_token.is_empty()).then(|| AccessToken::new(tokens.access_token.clone()))
    }

    /// When the access token in use expires (Unix seconds), `None` when
    /// TIDAL's answer gave no expiry. Read-only: for a caller that wakes
    /// itself before the expiry to call [`ensure_fresh`](Self::ensure_fresh)
    /// (TIDAL Connect's token upkeep).
    pub fn expires_at(&self) -> Option<i64> {
        self.tokens.read().unwrap().expires_at
    }

    /// Refresh the access token now if it expires within `margin` of now,
    /// has already expired, or has no known expiry (`expires_at: None`).
    /// Returns `Ok(true)` when this call refreshed.
    ///
    /// Shares the 401 path's single-flight lock and store save: a caller that
    /// waited while another refresh (from here or from a 401) completed sees
    /// the new token and returns `Ok(false)` without refreshing again. A
    /// failed refresh is the 401 path's error: `Unauthorized` when the
    /// session is gone, the transport error when the network failed.
    pub async fn ensure_fresh(&self, margin: Duration) -> Result<bool> {
        let checked = {
            let tokens = self.tokens.read().unwrap();
            if !refresh_due(tokens.expires_at, margin, auth::now_unix()) {
                return Ok(false);
            }
            tokens.access_token.clone()
        };
        let _guard = self.refresh_lock.lock().await;
        if self.bearer_token() != checked {
            return Ok(false);
        }
        self.refresh_locked().await?;
        Ok(true)
    }

    /// A generation counter that every successful token refresh bumps,
    /// whatever caused it (a 401, [`ensure_fresh`](Self::ensure_fresh)).
    /// Shared by every clone of this client. It carries no token: a holder
    /// that needs the new one asks the client for it.
    pub fn token_changes(&self) -> watch::Receiver<u64> {
        self.token_generation.subscribe()
    }

    /// A raw GET on the Connect cloud-queue base, with `get`'s retries and
    /// refresh-on-401; `connect_queue.rs` maps the statuses itself.
    pub(crate) async fn connect_queue_get(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<reqwest::Response> {
        self.get_raw_at(&self.connect_queue_base_url, path, params)
            .await
    }

    /// A raw write on the Connect cloud-queue base: a JSON body and an
    /// optional `If-Match`, with the write path's refresh-on-401, 429 retry
    /// and connect-only resend; `connect_queue.rs` maps the statuses itself.
    pub(crate) async fn connect_queue_write(
        &self,
        method: reqwest::Method,
        path: &str,
        params: &[(&str, String)],
        json: Option<&serde_json::Value>,
        if_match: Option<&str>,
    ) -> Result<reqwest::Response> {
        let body = json.map_or(Body::Empty, Body::Json);
        self.mutate_raw(
            method,
            &self.connect_queue_base_url,
            path,
            params,
            body,
            if_match.map(Precondition::IfMatch),
        )
        .await
    }

    /// The path as retry warnings show it: Connect cloud-queue paths carry
    /// queue and item ids, which logs never contain (spec §5.7).
    fn log_path<'a>(&self, base: &str, path: &'a str) -> &'a str {
        if base == self.connect_queue_base_url {
            "(connect queue)"
        } else {
            path
        }
    }

    pub async fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        let (value, _) = self.get_with_etag(path, params).await?;
        Ok(value)
    }

    /// GET that also returns the response `etag` header (playlist writes must
    /// send it verbatim in `If-None-Match`), sharing `get`'s single-flight
    /// refresh-on-401. A 401 that survives a *successful* refresh is an
    /// authorization failure, not an expired session.
    pub async fn get_with_etag<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<(T, Option<String>)> {
        let resp = self.get_raw_at(&self.base_url, path, params).await?;
        let etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        Ok((Self::decode(resp).await?, etag))
    }

    /// Send a form-encoded POST, refreshing once on 401 and honoring a
    /// `Retry-After` hint once on 429.
    pub async fn post_form(&self, path: &str, form: &[(&str, String)]) -> Result<()> {
        self.post_form_with_etag(path, form, None).await
    }

    /// Form POST with an optional `If-None-Match` value (playlist writes).
    pub async fn post_form_with_etag(
        &self,
        path: &str,
        form: &[(&str, String)],
        etag: Option<&str>,
    ) -> Result<()> {
        self.mutate(
            reqwest::Method::POST,
            &self.base_url,
            path,
            &[],
            Body::Form(form),
            etag.map(Precondition::IfNoneMatch),
        )
        .await
        .map(|_| ())
    }

    /// Send a DELETE, refreshing once on 401 and honoring a `Retry-After` hint
    /// once on 429.
    pub async fn delete(&self, path: &str) -> Result<()> {
        self.delete_with_etag(path, None).await
    }

    /// DELETE with an optional `If-None-Match` value (playlist writes).
    pub async fn delete_with_etag(&self, path: &str, etag: Option<&str>) -> Result<()> {
        self.mutate(
            reqwest::Method::DELETE,
            &self.base_url,
            path,
            &[],
            Body::Empty,
            etag.map(Precondition::IfNoneMatch),
        )
        .await
        .map(|_| ())
    }

    /// Send a PUT with query params on the v2 API and decode the JSON response.
    pub async fn put_json<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        let resp = self
            .mutate(
                reqwest::Method::PUT,
                &self.v2_base_url,
                path,
                params,
                Body::Empty,
                None,
            )
            .await?;
        decode_json(resp).await
    }

    /// PUT with query params on the v2 API, discarding the response body (several
    /// v2 collection writes answer 204).
    pub async fn put_v2(&self, path: &str, params: &[(&str, String)]) -> Result<()> {
        self.mutate(
            reqwest::Method::PUT,
            &self.v2_base_url,
            path,
            params,
            Body::Empty,
            None,
        )
        .await
        .map(|_| ())
    }

    /// POST a JSON:API document on the public OpenAPI base and decode the
    /// response. One `Idempotency-Key` covers the request and its resends (401
    /// refresh, 429), so a write TIDAL already applied is replayed, not repeated.
    /// Callers pass `countryCode` explicitly, as with `get_openapi`.
    pub async fn post_openapi<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
        doc: &serde_json::Value,
    ) -> Result<T> {
        let key = idempotency_key();
        let resp = self
            .mutate(
                reqwest::Method::POST,
                &self.openapi_base_url,
                path,
                params,
                Body::JsonApi(doc, &key),
                None,
            )
            .await?;
        decode_json(resp).await
    }

    /// PATCH a JSON:API document on the public OpenAPI base, discarding the
    /// response (profile edits). Callers pass `countryCode` explicitly.
    pub async fn patch_openapi(
        &self,
        path: &str,
        params: &[(&str, String)],
        doc: &serde_json::Value,
    ) -> Result<()> {
        let key = idempotency_key();
        self.mutate(
            reqwest::Method::PATCH,
            &self.openapi_base_url,
            path,
            params,
            Body::JsonApi(doc, &key),
            None,
        )
        .await
        .map(|_| ())
    }

    /// PUT a JPEG to a pre-signed upload link TIDAL handed out (artwork
    /// uploads). The link carries its own authorization, so no bearer token is
    /// sent; `content_md5` is the base64 MD5 the link was signed for.
    pub async fn put_upload(
        &self,
        url: &str,
        file: Vec<u8>,
        content_type: &str,
        content_md5: &str,
    ) -> Result<()> {
        let resp = self
            .http
            .put(url)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .header("Content-MD5", content_md5)
            .body(file)
            .send()
            .await?;
        Self::decode_status(resp).await.map(|_| ())
    }

    /// DELETE on the public OpenAPI base, with a JSON:API document when the
    /// endpoint takes one (relationship removals), discarding the response.
    pub async fn delete_openapi(
        &self,
        path: &str,
        params: &[(&str, String)],
        doc: Option<&serde_json::Value>,
    ) -> Result<()> {
        let key = idempotency_key();
        let body = match doc {
            Some(doc) => Body::JsonApi(doc, &key),
            None => Body::Empty,
        };
        self.mutate(
            reqwest::Method::DELETE,
            &self.openapi_base_url,
            path,
            params,
            body,
            None,
        )
        .await
        .map(|_| ())
    }

    /// Send a form-encoded POST and decode the JSON response, sharing the write
    /// verbs' refresh-on-401 and 429 retry behavior.
    pub async fn post_form_json<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
        form: &[(&str, String)],
    ) -> Result<T> {
        let resp = self
            .mutate(
                reqwest::Method::POST,
                &self.base_url,
                path,
                params,
                Body::Form(form),
                None,
            )
            .await?;
        decode_json(resp).await
    }

    /// Form POST returning JSON with an optional `If-None-Match` value.
    pub async fn post_form_json_with_etag<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
        form: &[(&str, String)],
        etag: Option<&str>,
    ) -> Result<T> {
        let resp = self
            .mutate(
                reqwest::Method::POST,
                &self.base_url,
                path,
                params,
                Body::Form(form),
                etag.map(Precondition::IfNoneMatch),
            )
            .await?;
        decode_json(resp).await
    }

    /// Walk every page of a TIDAL list endpoint, following `totalNumberOfItems`
    /// and `offset`, returning the concatenated `items`.
    ///
    /// Offsets index the full scanned list: TIDAL omits unavailable rows from
    /// `items` while still counting them in `totalNumberOfItems`, so each
    /// request advances by its requested window size. Advancing by the received
    /// count would re-scan the tail of the previous window and return
    /// duplicates.
    ///
    /// Once the first page reports a total, the remaining windows are known
    /// and are fetched [`PAGE_CONCURRENCY`] at a time, appended in offset
    /// order (Track 13: a 2 000-track playlist is 20 round trips, no longer
    /// 20 sequential ones). Without a total the walk stays sequential.
    ///
    /// With a total, windows up to it are read, empty ones included: a run of
    /// `page_size` unavailable rows comes back empty (issue #4), and whatever
    /// total such a window reports, it is not trusted as the end. The walk
    /// stops early only after [`MAX_EMPTY_RUN`] empty windows in a row, so a
    /// total that overstates the list costs a few empty requests, not one per
    /// window up to it (issue #10); that stop is logged as a warning.
    ///
    /// Every walk logs one line when it ends (items, windows, empty windows,
    /// TIDAL's total, time), and a long one also logs the total before it
    /// starts. Ids in the path are masked ([`log_path`]).
    pub async fn get_all_pages<T: DeserializeOwned>(
        &self,
        path: &str,
        base_params: &[(&str, String)],
        page_size: u32,
    ) -> Result<Vec<T>> {
        let started = std::time::Instant::now();
        let fetch = |offset: u32| {
            let mut params: Vec<(&str, String)> = base_params.to_vec();
            params.push(("limit", page_size.to_string()));
            params.push(("offset", offset.to_string()));
            async move { self.get::<ItemPage<T>>(path, &params).await }
        };
        let first = fetch(0).await?;
        let received = first.items.len() as u32;
        let total = first.total_number_of_items;
        let mut all: Vec<T> = first.items;
        let mut windows: u32 = 1;
        let mut empty: u32 = u32::from(received == 0);
        if total > 0 {
            // Windows after the first: every multiple of `page_size` below `total`.
            let more = (total - 1) / page_size.max(1);
            if more >= LONG_WALK_WINDOWS {
                tracing::info!(
                    "reading {}: TIDAL reports {total} items, {more} more windows of {page_size}",
                    log_path(path)
                );
            }
            // Offsets are made a group at a time: a total in the billions
            // must not allocate its whole offset list up front.
            let mut next = Some(page_size).filter(|offset| *offset < total);
            let mut empty_run = u32::from(received == 0);
            while let Some(start) = next {
                if empty_run >= MAX_EMPTY_RUN {
                    tracing::warn!(
                        "stopped reading {} at offset {start} of TIDAL's {total}: \
                         {empty_run} empty windows in a row",
                        log_path(path)
                    );
                    break;
                }
                let group: Vec<u32> =
                    std::iter::successors(Some(start), |offset| offset.checked_add(page_size))
                        .take_while(|offset| *offset < total)
                        .take(PAGE_CONCURRENCY)
                        .collect();
                next = group
                    .last()
                    .and_then(|offset| offset.checked_add(page_size))
                    .filter(|offset| *offset < total);
                let pages =
                    futures_util::future::try_join_all(group.iter().map(|&offset| fetch(offset)))
                        .await?;
                for page in pages {
                    windows += 1;
                    if page.items.is_empty() {
                        empty += 1;
                        empty_run += 1;
                    } else {
                        empty_run = 0;
                    }
                    all.extend(page.items);
                }
            }
        } else {
            // No total reported: walk until a short page.
            let mut offset = page_size;
            let mut last = received;
            while last == page_size {
                let page = fetch(offset).await?;
                last = page.items.len() as u32;
                windows += 1;
                empty += u32::from(page.items.is_empty());
                all.extend(page.items);
                offset = offset.saturating_add(page_size);
            }
        }
        tracing::info!(
            "read {}: {} items from {windows} windows ({empty} empty), TIDAL reported {total}, in {} ms",
            log_path(path),
            all.len(),
            started.elapsed().as_millis()
        );
        Ok(all)
    }

    async fn send_get_at(
        &self,
        base: &str,
        path: &str,
        params: &[(&str, String)],
        token: &str,
    ) -> Result<reqwest::Response> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if base == self.base_url.as_str() {
            query.push(("countryCode", self.session.country_code.clone()));
        }
        query.extend(params.iter().cloned());
        let url = format!(
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        );
        let web_page = base == self.v2_base_url.as_str()
            && WEB_PAGE_PATHS
                .iter()
                .any(|prefix| path.trim_start_matches('/').starts_with(prefix));
        let mut attempt = 1;
        loop {
            let mut request = self.http.get(&url).bearer_auth(token).query(&query);
            if web_page {
                request = request.header("x-tidal-client-version", WEB_CLIENT_VERSION);
            }
            let result = request.send().await;
            let (reason, attempts) = match &result {
                Err(e) if is_transport(e) => (display_chain(e), GET_ATTEMPTS),
                Err(e) if is_tls(e) => (display_chain(e), TLS_GET_ATTEMPTS),
                Ok(resp) if matches!(resp.status().as_u16(), 502..=504) => {
                    (format!("status {}", resp.status()), GET_ATTEMPTS)
                }
                _ => return Ok(result?),
            };
            if attempt >= attempts {
                return Ok(result?);
            }
            let wait = get_backoff(attempt);
            let shown = self.log_path(base, path);
            tracing::warn!(
                "GET {shown} failed ({reason}); retrying in {wait:?} ({attempt}/{attempts})"
            );
            tokio::time::sleep(wait).await;
            attempt += 1;
        }
    }

    /// GET on the v2 API base (no `countryCode`), sharing `get`'s refresh-on-401.
    pub async fn get_v2<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        self.get_at_base(&self.v2_base_url, path, params).await
    }

    /// GET on the public OpenAPI base (JSON:API). Callers pass `countryCode`
    /// explicitly; the base does not get it injected like the v1 base.
    pub async fn get_openapi<T: DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        self.get_at_base(&self.openapi_base_url, path, params).await
    }

    /// Shared non-v1 GET: refresh-on-401, then decode.
    async fn get_at_base<T: DeserializeOwned>(
        &self,
        base: &str,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<T> {
        let resp = self.get_raw_at(base, path, params).await?;
        Self::decode(resp).await
    }

    /// Shared GET on any base: retries (`send_get_at`), then refresh-on-401.
    /// The status is left to the caller.
    async fn get_raw_at(
        &self,
        base: &str,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<reqwest::Response> {
        let token = self.bearer_token();
        let mut resp = self.send_get_at(base, path, params, &token).await?;
        let mut refreshed = false;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            self.try_refresh(&token).await?;
            refreshed = true;
            resp = self
                .send_get_at(base, path, params, &self.bearer_token())
                .await?;
        }
        if refreshed && resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Forbidden);
        }
        Ok(resp)
    }

    /// Shared write path: v1 bases get the `countryCode` query, 401 refreshes
    /// once, 429 retries once after `Retry-After`, and non-success statuses map
    /// to errors.
    async fn mutate(
        &self,
        method: reqwest::Method,
        base: &str,
        path: &str,
        params: &[(&str, String)],
        body: Body<'_>,
        etag: Option<Precondition<'_>>,
    ) -> Result<reqwest::Response> {
        let resp = self
            .mutate_raw(method, base, path, params, body, etag)
            .await?;
        Self::decode_status(resp).await
    }

    /// `mutate` without the final status mapping.
    async fn mutate_raw(
        &self,
        method: reqwest::Method,
        base: &str,
        path: &str,
        params: &[(&str, String)],
        body: Body<'_>,
        etag: Option<Precondition<'_>>,
    ) -> Result<reqwest::Response> {
        let country_code = base == self.base_url.as_str();
        let token = self.bearer_token();
        let mut refreshed = false;
        let mut resp = self
            .send_mutation(
                &method,
                base,
                path,
                params,
                body,
                &token,
                country_code,
                etag,
            )
            .await?;
        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            self.try_refresh(&token).await?;
            refreshed = true;
            resp = self
                .send_mutation(
                    &method,
                    base,
                    path,
                    params,
                    body,
                    &self.bearer_token(),
                    country_code,
                    etag,
                )
                .await?;
        }
        // A 401 that survives a successful refresh is a permission failure;
        // only a failed refresh means the session is gone.
        if refreshed && resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(Error::Forbidden);
        }
        if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            tokio::time::sleep(Self::retry_after(&resp)).await;
            resp = self
                .send_mutation(
                    &method,
                    base,
                    path,
                    params,
                    body,
                    &self.bearer_token(),
                    country_code,
                    etag,
                )
                .await?;
        }
        Ok(resp)
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_mutation(
        &self,
        method: &reqwest::Method,
        base: &str,
        path: &str,
        params: &[(&str, String)],
        body: Body<'_>,
        token: &str,
        country_code: bool,
        etag: Option<Precondition<'_>>,
    ) -> Result<reqwest::Response> {
        let mut query: Vec<(&str, String)> = if country_code {
            vec![("countryCode", self.session.country_code.clone())]
        } else {
            Vec::new()
        };
        query.extend(params.iter().cloned());
        let url = format!(
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        );
        let send = || {
            let mut request = self
                .http
                .request(method.clone(), &url)
                .bearer_auth(token)
                .query(&query);
            match body {
                Body::Empty | Body::Form([]) => {}
                Body::Form(form) => request = request.form(form),
                Body::JsonApi(doc, key) => {
                    request = request
                        .header(reqwest::header::CONTENT_TYPE, JSON_API)
                        .header(reqwest::header::ACCEPT, JSON_API)
                        .header("Idempotency-Key", key)
                        .body(doc.to_string());
                }
                Body::Json(doc) => request = request.json(doc),
            }
            match etag {
                Some(Precondition::IfNoneMatch(value)) => {
                    request = request.header(reqwest::header::IF_NONE_MATCH, value);
                }
                Some(Precondition::IfMatch(value)) => {
                    request = request.header(reqwest::header::IF_MATCH, value);
                }
                None => {}
            }
            request.send()
        };
        match send().await {
            // Writes are not idempotent: retry only when the connection never
            // opened, so the server cannot have seen the request. A TLS
            // failure is not retried here (a GET gets one retry,
            // `TLS_GET_ATTEMPTS`): a write stays conservative.
            Err(e) if e.is_connect() && !is_tls(&e) => {
                let wait = get_backoff(1);
                let shown = self.log_path(base, path);
                tracing::warn!(
                    "{method} {shown} could not connect ({}); retrying in {wait:?}",
                    display_chain(&e)
                );
                tokio::time::sleep(wait).await;
                Ok(send().await?)
            }
            result => Ok(result?),
        }
    }

    /// `Retry-After` in whole seconds, capped at 5s; a missing or HTTP-date
    /// value falls back to 1s.
    fn retry_after(resp: &reqwest::Response) -> std::time::Duration {
        resp.headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok())
            .map(|secs| std::time::Duration::from_secs(secs.min(5)))
            .unwrap_or(std::time::Duration::from_secs(1))
    }

    /// Refresh the access token once per expiry, even when many requests hit a
    /// 401 concurrently. `stale_access_token` is the token that just failed; if
    /// another task already refreshed while we waited for the lock, the current
    /// in-memory token will differ and we skip the redundant refresh.
    async fn try_refresh(&self, stale_access_token: &str) -> Result<()> {
        let _guard = self.refresh_lock.lock().await;
        if self.bearer_token() != stale_access_token {
            return Ok(());
        }
        self.refresh_locked().await
    }

    /// The refresh itself; the caller holds `refresh_lock`. Bumps the token
    /// generation as soon as the new tokens are in use, before the store
    /// save, so a failed save still tells holders the token changed.
    async fn refresh_locked(&self) -> Result<()> {
        let refresh_token = self
            .tokens
            .read()
            .unwrap()
            .refresh_token
            .clone()
            .ok_or(Error::Unauthorized)?;
        let new_tokens = match auth::refresh(
            &self.http,
            &self.token_url,
            &refresh_token,
            Some(refresh_token.as_str()),
        )
        .await
        {
            Ok(tokens) => tokens,
            // The access token was rejected and the refresh failed for a
            // non-transport reason: the session is gone (TIDAL answers
            // `400 invalid_grant` for a revoked refresh token). Surface it as
            // `Unauthorized` so the UI offers a re-login instead of a raw API
            // error with a Retry that can never succeed.
            // A TLS failure is the network, not a revoked login (issue #10).
            Err(e @ (Error::Http(_) | Error::Io(_) | Error::Tls(_))) => return Err(e),
            Err(_) => return Err(Error::Unauthorized),
        };
        *self.tokens.write().unwrap() = new_tokens.clone();
        self.token_generation
            .send_modify(|generation| *generation = generation.wrapping_add(1));
        self.store.save(&new_tokens)?;
        Ok(())
    }

    async fn decode<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
        decode_json(Self::decode_status(resp).await?).await
    }

    /// Map a non-success status to an error, returning the response otherwise.
    pub(crate) async fn decode_status(resp: reqwest::Response) -> Result<reqwest::Response> {
        match resp.status() {
            s if s.is_success() => Ok(resp),
            reqwest::StatusCode::UNAUTHORIZED => Err(Error::Unauthorized),
            reqwest::StatusCode::FORBIDDEN => Err(Error::Forbidden),
            reqwest::StatusCode::NOT_FOUND => Err(Error::NotFound(resp.url().path().to_string())),
            reqwest::StatusCode::TOO_MANY_REQUESTS => Err(Error::RateLimited),
            s => Err(Error::Api {
                status: s.as_u16(),
                message: resp.text().await.unwrap_or_default(),
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::token_store::MemoryStore;
    use serde::Deserialize;
    use wiremock::matchers::{body_string_contains, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[derive(Deserialize, PartialEq, Debug)]
    struct Thing {
        value: u32,
    }

    fn session() -> SessionInfo {
        SessionInfo {
            session_id: "s".into(),
            country_code: "GR".into(),
            user_id: 1,
        }
    }

    fn tokens() -> TokenSet {
        TokenSet {
            access_token: "old".into(),
            refresh_token: Some("rt".into()),
            token_type: "Bearer".into(),
            expires_at: None,
        }
    }

    #[tokio::test]
    async fn get_parses_success() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 7})))
            .mount(&server)
            .await;
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store,
        );
        let t: Thing = client.get("tracks/1", &[]).await.unwrap();
        assert_eq!(t.value, 7);
    }

    #[tokio::test]
    async fn get_maps_a_json_shape_mismatch_to_json_error_with_detail() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"value": "seven"}"#))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        match &err {
            Error::Json(e) => {
                assert!(
                    e.to_string().contains("expected u32"),
                    "lost the serde detail: {e}"
                );
            }
            other => panic!("expected Error::Json, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn get_maps_a_non_json_body_to_json_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>not json</html>"))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        assert!(
            matches!(err, Error::Json(_)),
            "expected Error::Json, got {err:?}"
        );
    }

    #[tokio::test]
    async fn get_refreshes_once_on_401() {
        let server = MockServer::start().await;
        // First call with old token -> 401
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(wiremock::matchers::header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        // Retry with refreshed token -> 200
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(wiremock::matchers::header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 9})))
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server).await;

        let store = Arc::new(MemoryStore::default());
        store.save(&tokens()).unwrap();
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store.clone(),
        );
        let t: Thing = client.get("tracks/1", &[]).await.unwrap();
        assert_eq!(t.value, 9);
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
    }

    #[tokio::test]
    async fn concurrent_401s_refresh_exactly_once() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(wiremock::matchers::header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(wiremock::matchers::header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 5})))
            .mount(&server)
            .await;
        // Exactly one token POST is allowed for two concurrent 401s.
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .expect(1)
            .mount(&server).await;

        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store.clone(),
        );
        let c1 = client.clone();
        let c2 = client.clone();
        let (a, b) = tokio::join!(
            async move { c1.get::<Thing>("tracks/1", &[]).await },
            async move { c2.get::<Thing>("tracks/1", &[]).await }
        );
        assert_eq!(a.unwrap().value, 5);
        assert_eq!(b.unwrap().value, 5);
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
    }

    #[tokio::test]
    async fn get_without_refresh_token_is_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        let store = Arc::new(MemoryStore::default());
        let no_refresh = TokenSet {
            access_token: "old".into(),
            refresh_token: None,
            token_type: "Bearer".into(),
            expires_at: None,
        };
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            no_refresh,
            store,
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        assert!(matches!(err, Error::Unauthorized));
    }

    /// A revoked refresh token makes TIDAL answer `400 invalid_grant`; the
    /// client must surface that as `Unauthorized` so the UI can offer a
    /// re-login instead of a retryable API error.
    #[tokio::test]
    async fn refresh_rejected_with_invalid_grant_is_unauthorized() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(wiremock::matchers::header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "invalid_grant",
                "error_description": "refresh token is invalid"
            })))
            .mount(&server)
            .await;
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store,
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        assert!(
            matches!(err, Error::Unauthorized),
            "expected Unauthorized, got {err:?}"
        );
    }

    #[tokio::test]
    async fn get_maps_429_and_404() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/a"))
            .respond_with(ResponseTemplate::new(429))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/b"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        assert!(matches!(
            client.get::<Thing>("a", &[]).await.unwrap_err(),
            Error::RateLimited
        ));
        assert!(matches!(
            client.get::<Thing>("b", &[]).await.unwrap_err(),
            Error::NotFound(_)
        ));
    }

    #[tokio::test]
    async fn post_form_sends_form_and_succeeds() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/1/favorites/tracks"))
            .and(header("authorization", "Bearer old"))
            .and(body_string_contains("trackId=7"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        client
            .post_form("users/1/favorites/tracks", &[("trackId", "7".to_string())])
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn delete_maps_no_content_to_ok() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/users/1/favorites/tracks/7"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        client.delete("users/1/favorites/tracks/7").await.unwrap();
    }

    #[tokio::test]
    async fn post_form_refreshes_once_on_401() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/1/favorites/tracks"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/users/1/favorites/tracks"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server).await;
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store.clone(),
        );
        client
            .post_form("users/1/favorites/tracks", &[("trackId", "7".to_string())])
            .await
            .unwrap();
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
    }

    #[tokio::test]
    async fn post_form_retries_once_on_429_with_retry_after() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let server = MockServer::start().await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let responder = {
            let attempts = attempts.clone();
            move |_req: &wiremock::Request| {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    ResponseTemplate::new(429).insert_header("retry-after", "0")
                } else {
                    ResponseTemplate::new(200)
                }
            }
        };
        Mock::given(method("POST"))
            .and(path("/users/1/favorites/tracks"))
            .respond_with(responder)
            .expect(2)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        client
            .post_form("users/1/favorites/tracks", &[("trackId", "7".to_string())])
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn post_form_gives_up_after_a_second_429() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/users/1/favorites/tracks"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
            .expect(2)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client
            .post_form("users/1/favorites/tracks", &[("trackId", "7".to_string())])
            .await
            .unwrap_err();
        assert!(
            matches!(err, Error::RateLimited),
            "expected RateLimited, got {err:?}"
        );
    }

    #[tokio::test]
    async fn put_json_targets_v2_without_country_code() {
        let server = MockServer::start().await;
        let responder = |req: &wiremock::Request| {
            let has_country = req.url.query_pairs().any(|(key, _)| key == "countryCode");
            if has_country {
                ResponseTemplate::new(500)
            } else {
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 3}))
            }
        };
        Mock::given(method("PUT"))
            .and(path("/v2/things"))
            .and(query_param("name", "mix"))
            .respond_with(responder)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let thing: Thing = client
            .put_json("things", &[("name", "mix".to_string())])
            .await
            .unwrap();
        assert_eq!(thing.value, 3);
    }

    #[tokio::test]
    async fn post_openapi_sends_json_api_and_keeps_its_idempotency_key_across_a_refresh() {
        use std::sync::Mutex;
        let server = MockServer::start().await;
        let keys = Arc::new(Mutex::new(Vec::<String>::new()));
        let responder = {
            let keys = keys.clone();
            move |req: &wiremock::Request| {
                let key = req
                    .headers
                    .get("idempotency-key")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                keys.lock().unwrap().push(key);
                let auth = req
                    .headers
                    .get("authorization")
                    .and_then(|v| v.to_str().ok());
                if auth == Some("Bearer old") {
                    ResponseTemplate::new(401)
                } else {
                    ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 5}))
                }
            }
        };
        Mock::given(method("POST"))
            .and(path("/openapi/v2/things"))
            .and(header("content-type", "application/vnd.api+json"))
            .and(query_param("countryCode", "GR"))
            .and(body_string_contains("\"type\":\"tracks\""))
            .respond_with(responder)
            .expect(2)
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server).await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let doc = serde_json::json!({"data": [{"type": "tracks", "id": "7"}]});
        let thing: Thing = client
            .post_openapi("things", &[("countryCode", "GR".to_string())], &doc)
            .await
            .unwrap();
        assert_eq!(thing.value, 5);
        let keys = keys.lock().unwrap();
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].len(), 36, "a UUID key is sent");
        assert_eq!(keys[0], keys[1], "the resend repeats the key");
    }

    #[tokio::test]
    async fn delete_openapi_sends_the_document_when_given() {
        let server = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/openapi/v2/things/relationships/items"))
            .and(header("content-type", "application/vnd.api+json"))
            .and(body_string_contains("\"id\":\"7\""))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({})))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("DELETE"))
            .and(path("/openapi/v2/shares/s-1"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let doc = serde_json::json!({"data": [{"type": "tracks", "id": "7"}]});
        client
            .delete_openapi("things/relationships/items", &[], Some(&doc))
            .await
            .unwrap();
        client
            .delete_openapi("shares/s-1", &[], None)
            .await
            .unwrap();
    }

    #[test]
    fn idempotency_keys_are_distinct_v4_uuids() {
        let a = idempotency_key();
        let b = idempotency_key();
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4", "version nibble");
    }

    #[tokio::test]
    async fn put_json_refreshes_once_on_401() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v2/things"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path("/v2/things"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 9})))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .expect(1)
            .mount(&server)
            .await;
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            store.clone(),
        );
        let thing: Thing = client.put_json("things", &[]).await.unwrap();
        assert_eq!(thing.value, 9);
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
    }

    #[tokio::test]
    async fn post_form_json_retries_once_on_429() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let server = MockServer::start().await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let responder = {
            let attempts = attempts.clone();
            move |_req: &wiremock::Request| {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    ResponseTemplate::new(429).insert_header("retry-after", "0")
                } else {
                    ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 4}))
                }
            }
        };
        Mock::given(method("POST"))
            .and(path("/playlists/p/items"))
            .and(body_string_contains("a=b"))
            .respond_with(responder)
            .expect(2)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let thing: Thing = client
            .post_form_json("playlists/p/items", &[], &[("a", "b".to_string())])
            .await
            .unwrap();
        assert_eq!(thing.value, 4);
    }

    #[tokio::test]
    async fn put_json_retries_once_on_429() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let server = MockServer::start().await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let responder = {
            let attempts = attempts.clone();
            move |_req: &wiremock::Request| {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    ResponseTemplate::new(429).insert_header("retry-after", "0")
                } else {
                    ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 6}))
                }
            }
        };
        Mock::given(method("PUT"))
            .and(path("/v2/things"))
            .respond_with(responder)
            .expect(2)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let thing: Thing = client.put_json("things", &[]).await.unwrap();
        assert_eq!(thing.value, 6);
    }

    #[tokio::test]
    async fn get_with_etag_returns_the_header_verbatim() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/playlists/p"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("etag", "\"e1\"")
                    .set_body_json(serde_json::json!({"value": 1})),
            )
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let (thing, etag) = client
            .get_with_etag::<Thing>("playlists/p", &[])
            .await
            .unwrap();
        assert_eq!(thing.value, 1);
        assert_eq!(etag.as_deref(), Some("\"e1\""));
    }

    #[tokio::test]
    async fn post_form_with_etag_sends_if_none_match() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/playlists/p/items"))
            .and(header("if-none-match", "\"e1\""))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        client
            .post_form_with_etag("playlists/p/items", &[], Some("\"e1\""))
            .await
            .unwrap();
    }

    #[test]
    fn log_path_masks_every_segment_with_an_id() {
        assert_eq!(
            log_path("users/123456/favorites/artists"),
            "users/*/favorites/artists"
        );
        assert_eq!(
            log_path("/playlists/3f2b1c9e-aa01-4c2d-9e8f-0123456789ab/tracks"),
            "playlists/*/tracks"
        );
        assert_eq!(log_path("artists/42/albums"), "artists/*/albums");
        assert_eq!(log_path("things"), "things");
    }

    #[tokio::test]
    async fn get_all_pages_advances_by_the_requested_window_not_the_received_count() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/things"))
            .and(query_param("offset", "0"))
            .and(query_param("limit", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{"value": 1}],
                "totalNumberOfItems": 3, "limit": 2, "offset": 0
            })))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/things"))
            .and(query_param("offset", "2"))
            .and(query_param("limit", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [{"value": 2}, {"value": 3}],
                "totalNumberOfItems": 3, "limit": 2, "offset": 2
            })))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let things: Vec<Thing> = client.get_all_pages("things", &[], 2).await.unwrap();
        assert_eq!(
            things.len(),
            3,
            "a page omitted an unavailable row; the walk must not re-read it"
        );
        assert_eq!(things[0].value, 1);
        assert_eq!(things[1].value, 2);
        assert_eq!(things[2].value, 3);
    }

    /// Mount one `/things` window per `(offset, values, total)`.
    async fn things_server(windows: &[(u32, &[u32], u32)]) -> MockServer {
        let server = MockServer::start().await;
        for &(offset, values, total) in windows {
            let items: Vec<_> = values
                .iter()
                .map(|v| serde_json::json!({ "value": v }))
                .collect();
            Mock::given(method("GET"))
                .and(path("/things"))
                .and(query_param("offset", offset.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "items": items, "totalNumberOfItems": total, "limit": 2, "offset": offset
                })))
                .mount(&server)
                .await;
        }
        server
    }

    async fn walk_things(server: &MockServer) -> Vec<u32> {
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let things: Vec<Thing> = client.get_all_pages("things", &[], 2).await.unwrap();
        things.iter().map(|t| t.value).collect()
    }

    /// Issue #4: a window made only of unavailable rows comes back empty but
    /// still reports the total; the rows after it must not be lost.
    #[tokio::test]
    async fn get_all_pages_walks_past_an_empty_window_that_reports_the_total() {
        let server =
            things_server(&[(0, &[1, 2], 7), (2, &[], 7), (4, &[], 7), (6, &[7], 7)]).await;
        assert_eq!(walk_things(&server).await, vec![1, 2, 7]);
    }

    #[tokio::test]
    async fn get_all_pages_walks_past_an_empty_first_window() {
        let server = things_server(&[(0, &[], 3), (2, &[3], 3)]).await;
        assert_eq!(walk_things(&server).await, vec![3]);
    }

    /// An empty window may report no total (0); it is still read past, up to
    /// the first page's total, so neither a run of unavailable rows nor a
    /// stale total loses rows. Every window is requested once.
    #[tokio::test]
    async fn get_all_pages_reads_to_the_total_past_empty_windows_without_one() {
        let server = things_server(&[
            (0, &[1, 2], 12),
            (2, &[], 0),
            (4, &[], 0),
            (6, &[], 0),
            (8, &[9], 0),
            (10, &[], 0),
        ])
        .await;
        assert_eq!(walk_things(&server).await, vec![1, 2, 9]);
        let mut offsets: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter_map(|r| {
                r.url
                    .query_pairs()
                    .find(|(k, _)| k == "offset")
                    .map(|(_, v)| v.into_owned())
            })
            .collect();
        offsets.sort_by_key(|o| o.parse::<u32>().unwrap());
        assert_eq!(offsets, ["0", "2", "4", "6", "8", "10"]);
    }

    /// Issue #10: a total far above the list no longer walks every window up
    /// to it; the walk stops after `MAX_EMPTY_RUN` empty windows in a row
    /// (at most one concurrent group past it).
    #[tokio::test]
    async fn get_all_pages_stops_after_a_long_run_of_empty_windows() {
        let server = things_server(&[(0, &[1, 2], 1_000_000)]).await;
        // Every other window: empty, still reporting the inflated total.
        Mock::given(method("GET"))
            .and(path("/things"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "items": [], "totalNumberOfItems": 1_000_000, "limit": 2
            })))
            .mount(&server)
            .await;
        assert_eq!(walk_things(&server).await, vec![1, 2]);
        let requests = server.received_requests().await.unwrap().len();
        let most = 1 + (MAX_EMPTY_RUN as usize) + PAGE_CONCURRENCY;
        assert!(
            requests <= most,
            "{requests} requests; at most {most} expected"
        );
    }

    /// A run of empty windows one short of the cap is read past (issue #4).
    #[tokio::test]
    async fn get_all_pages_reads_past_a_run_of_empty_windows_below_the_cap() {
        let run = MAX_EMPTY_RUN - 1;
        let last = 2 + run * 2;
        let total = last + 1;
        let mut windows: Vec<(u32, &[u32], u32)> = vec![(0, &[1, 2], total)];
        windows.extend((0..run).map(|i| (2 + i * 2, &[][..], total)));
        let tail = [total];
        windows.push((last, &tail, total));
        let server = things_server(&windows).await;
        assert_eq!(walk_things(&server).await, vec![1, 2, total]);
    }

    /// Track 13: windows after the first run concurrently (later ones answer
    /// first here) yet land in offset order, and each is requested once.
    #[tokio::test]
    async fn get_all_pages_fetches_known_windows_concurrently_in_order() {
        let server = MockServer::start().await;
        for page in 0..5u64 {
            let offset = page * 2;
            let items: Vec<_> = (offset..(offset + 2).min(9))
                .map(|v| serde_json::json!({ "value": v }))
                .collect();
            Mock::given(method("GET"))
                .and(path("/things"))
                .and(query_param("offset", offset.to_string()))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_delay(std::time::Duration::from_millis(80 - page * 15))
                        .set_body_json(serde_json::json!({
                            "items": items, "totalNumberOfItems": 9, "limit": 2, "offset": offset
                        })),
                )
                .expect(1)
                .mount(&server)
                .await;
        }
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let things: Vec<Thing> = client.get_all_pages("things", &[], 2).await.unwrap();
        let values: Vec<u64> = things.iter().map(|t| t.value as u64).collect();
        assert_eq!(values, (0..9).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn get_all_pages_without_a_total_walks_to_a_short_page() {
        let server = MockServer::start().await;
        for (offset, items) in [(0, vec![1, 2]), (2, vec![3, 4]), (4, vec![5])] {
            let items: Vec<_> = items
                .into_iter()
                .map(|v| serde_json::json!({ "value": v }))
                .collect();
            Mock::given(method("GET"))
                .and(path("/things"))
                .and(query_param("offset", offset.to_string()))
                .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                    "items": items, "totalNumberOfItems": 0, "limit": 2, "offset": offset
                })))
                .expect(1)
                .mount(&server)
                .await;
        }
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let things: Vec<Thing> = client.get_all_pages("things", &[], 2).await.unwrap();
        assert_eq!(
            things.iter().map(|t| t.value).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );
    }

    /// Issue #10: a read whose secure connection fails gets one quick retry
    /// (the reporter's interference comes and goes), not the three a dropped
    /// connection gets; a write is not retried.
    #[tokio::test]
    async fn a_tls_failure_is_retried_once_for_a_read_never_for_a_write() {
        use std::sync::atomic::Ordering;
        let (port, connections) = crate::error::tests::plain_text_server();
        let base = format!("https://127.0.0.1:{port}");
        let client = TidalClient::new(
            http_client(),
            base.clone(),
            format!("{base}/token"),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        assert!(matches!(err, Error::Tls(_)), "got {err:?}");
        assert_eq!(
            connections.load(Ordering::SeqCst),
            TLS_GET_ATTEMPTS as usize,
            "a read gets exactly one retry"
        );
        let err = client.post_form("playlists/p", &[]).await.unwrap_err();
        assert!(matches!(err, Error::Tls(_)), "got {err:?}");
        assert_eq!(
            connections.load(Ordering::SeqCst),
            TLS_GET_ATTEMPTS as usize + 1,
            "a write was retried"
        );
    }

    #[tokio::test]
    async fn get_401_after_a_successful_refresh_is_forbidden() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server).await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client.get::<Thing>("tracks/1", &[]).await.unwrap_err();
        assert!(
            matches!(err, Error::Forbidden),
            "expected Forbidden, got {err:?}"
        );
    }

    #[tokio::test]
    async fn post_form_401_after_a_successful_refresh_is_forbidden() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/playlists/p"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/playlists/p"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("POST")).and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
            })))
            .mount(&server).await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let err = client.post_form("playlists/p", &[]).await.unwrap_err();
        assert!(
            matches!(err, Error::Forbidden),
            "expected Forbidden, got {err:?}"
        );
    }

    #[tokio::test]
    async fn get_v2_targets_v2_without_country_code() {
        let server = MockServer::start().await;
        let responder = |req: &wiremock::Request| {
            let has_country = req.url.query_pairs().any(|(key, _)| key == "countryCode");
            if has_country {
                ResponseTemplate::new(500)
            } else {
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 8}))
            }
        };
        Mock::given(method("GET"))
            .and(path("/v2/things"))
            .and(query_param("limit", "50"))
            .respond_with(responder)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        let thing: Thing = client
            .get_v2("things", &[("limit", "50".to_string())])
            .await
            .unwrap();
        assert_eq!(thing.value, 8);
    }

    /// Only the v2 page endpoints (home, artist) get the client version
    /// header they demand.
    #[tokio::test]
    async fn client_version_header_goes_to_v2_page_paths_only() {
        let server = MockServer::start().await;
        let responder = |req: &wiremock::Request| {
            let sent = req.headers.contains_key("x-tidal-client-version");
            let url_path = req.url.path();
            let page = url_path.starts_with("/v2/home/") || url_path.starts_with("/v2/artist/");
            if sent == page {
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 1}))
            } else {
                ResponseTemplate::new(400)
            }
        };
        Mock::given(method("GET"))
            .respond_with(responder)
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        for path in ["home/feed/static", "artist/7", "artists/7", "things"] {
            let thing: Thing = client.get_v2(path, &[]).await.unwrap();
            assert_eq!(thing.value, 1, "{path}");
        }
        let thing: Thing = client.get("home/feed/static", &[]).await.unwrap();
        assert_eq!(thing.value, 1, "v1");
    }

    #[tokio::test]
    async fn put_v2_targets_v2_and_tolerates_an_empty_body() {
        let server = MockServer::start().await;
        Mock::given(method("PUT"))
            .and(path("/v2/folders/rename"))
            .and(query_param("name", "New"))
            .respond_with(ResponseTemplate::new(204))
            .mount(&server)
            .await;
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        client
            .put_v2("folders/rename", &[("name", "New".to_string())])
            .await
            .unwrap();
    }

    fn client_at(base: String) -> TidalClient {
        TidalClient::new(
            http_client(),
            base.clone(),
            format!("{base}/token"),
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        )
    }

    /// A raw HTTP server that hangs up on the first `drops` connections after
    /// reading their request (as a stale keep-alive socket or a reset does),
    /// then answers `{"value": 5}`. Returns its base URL and a count of
    /// accepted connections.
    fn flaky_server(drops: usize) -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        use std::io::{Read, Write};
        use std::sync::atomic::{AtomicUsize, Ordering};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let accepted = Arc::new(AtomicUsize::new(0));
        let count = accepted.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let n = count.fetch_add(1, Ordering::SeqCst);
                let mut request = Vec::new();
                let mut buf = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => request.extend_from_slice(&buf[..read]),
                    }
                }
                if n < drops {
                    continue; // dropping `stream` closes it without a response
                }
                let body = r#"{"value": 5}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (base, accepted)
    }

    #[tokio::test]
    async fn get_retries_a_connection_dropped_before_the_response() {
        let (base, accepted) = flaky_server(2);
        let t: Thing = client_at(base)
            .get("tracks/1/playbackinfo", &[])
            .await
            .unwrap();
        assert_eq!(t.value, 5);
        assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn get_gives_up_after_three_dropped_connections() {
        let (base, accepted) = flaky_server(usize::MAX);
        let err = client_at(base)
            .get::<Thing>("tracks/1", &[])
            .await
            .unwrap_err();
        assert!(err.is_transient(), "got {err:?}");
        assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn get_retries_a_gateway_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(503))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 4})))
            .mount(&server)
            .await;
        let t: Thing = client_at(server.uri()).get("tracks/1", &[]).await.unwrap();
        assert_eq!(t.value, 4);
    }

    #[tokio::test]
    async fn get_does_not_retry_a_plain_server_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .respond_with(ResponseTemplate::new(500))
            .expect(1)
            .mount(&server)
            .await;
        let err = client_at(server.uri())
            .get::<Thing>("tracks/1", &[])
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Api { status: 500, .. }), "got {err:?}");
    }

    fn tokens_expiring_at(expires_at: Option<i64>) -> TokenSet {
        TokenSet {
            expires_at,
            ..tokens()
        }
    }

    fn client_with(server: &MockServer, tokens: TokenSet) -> (TidalClient, Arc<MemoryStore>) {
        let store = Arc::new(MemoryStore::default());
        let client = TidalClient::new(
            reqwest::Client::new(),
            server.uri(),
            format!("{}/token", server.uri()),
            session(),
            tokens,
            store.clone(),
        );
        (client, store)
    }

    async fn mount_token(server: &MockServer, expect: u64) {
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(Duration::from_millis(50))
                    .set_body_json(serde_json::json!({
                        "access_token": "new", "refresh_token": "rt2", "token_type": "Bearer", "expires_in": 3600
                    })),
            )
            .expect(expect)
            .mount(server)
            .await;
    }

    const MARGIN: Duration = Duration::from_secs(300);

    #[test]
    fn refresh_due_covers_the_margin_the_past_and_an_unknown_expiry() {
        let now = 1_000_000;
        assert!(refresh_due(None, MARGIN, now));
        assert!(refresh_due(Some(now - 10), MARGIN, now));
        assert!(refresh_due(Some(now + 300), MARGIN, now));
        assert!(!refresh_due(Some(now + 301), MARGIN, now));
        assert!(refresh_due(Some(i64::MIN), Duration::MAX, now));
    }

    #[tokio::test]
    async fn ensure_fresh_refreshes_inside_the_margin() {
        let server = MockServer::start().await;
        mount_token(&server, 1).await;
        let soon = auth::now_unix() + 60;
        let (client, store) = client_with(&server, tokens_expiring_at(Some(soon)));
        let changes = client.token_changes();
        assert!(client.ensure_fresh(MARGIN).await.unwrap());
        assert_eq!(client.bearer_token(), "new");
        assert_eq!(store.load().unwrap().unwrap().access_token, "new");
        assert_eq!(*changes.borrow(), 1);
    }

    #[tokio::test]
    async fn the_public_access_token_follows_a_refresh_and_stays_redacted() {
        let server = MockServer::start().await;
        mount_token(&server, 1).await;
        let soon = auth::now_unix() + 60;
        let (client, _) = client_with(&server, tokens_expiring_at(Some(soon)));
        let before = client.access_token().expect("a token");
        assert_eq!(before.expose(), "old");
        assert!(client.ensure_fresh(MARGIN).await.unwrap());
        let after = client.access_token().expect("a token");
        assert_eq!(after.expose(), "new");
        let shown = format!("{after:?}");
        assert!(!shown.contains("new"), "{shown}");
        assert!(shown.contains("redacted"), "{shown}");

        let empty = TokenSet {
            access_token: String::new(),
            ..tokens_expiring_at(None)
        };
        let (client, _) = client_with(&server, empty);
        assert!(client.access_token().is_none());
    }

    #[tokio::test]
    async fn ensure_fresh_refreshes_an_expired_token() {
        let server = MockServer::start().await;
        mount_token(&server, 1).await;
        let past = auth::now_unix() - 60;
        let (client, _) = client_with(&server, tokens_expiring_at(Some(past)));
        assert!(client.ensure_fresh(MARGIN).await.unwrap());
    }

    #[tokio::test]
    async fn ensure_fresh_outside_the_margin_is_a_no_op() {
        let server = MockServer::start().await;
        mount_token(&server, 0).await;
        let later = auth::now_unix() + 3600;
        let (client, _) = client_with(&server, tokens_expiring_at(Some(later)));
        let mut changes = client.token_changes();
        assert!(!client.ensure_fresh(MARGIN).await.unwrap());
        assert_eq!(client.bearer_token(), "old");
        assert!(!changes.has_changed().unwrap(), "a no-op must not bump");
        assert_eq!(*changes.borrow_and_update(), 0);
    }

    #[tokio::test]
    async fn ensure_fresh_refreshes_an_unknown_expiry() {
        let server = MockServer::start().await;
        mount_token(&server, 1).await;
        let (client, _) = client_with(&server, tokens_expiring_at(None));
        assert!(client.ensure_fresh(MARGIN).await.unwrap());
        assert_eq!(client.bearer_token(), "new");
    }

    #[tokio::test]
    async fn concurrent_ensure_fresh_callers_refresh_once() {
        let server = MockServer::start().await;
        mount_token(&server, 1).await;
        // No expiry: the waiter must not refresh again even though the new
        // token's expiry would also count as due under a huge margin.
        let (client, _) = client_with(&server, tokens_expiring_at(None));
        let changes = client.token_changes();
        let (c1, c2) = (client.clone(), client.clone());
        let (a, b) = tokio::join!(
            async move { c1.ensure_fresh(Duration::MAX).await },
            async move { c2.ensure_fresh(Duration::MAX).await }
        );
        let mut results = [a.unwrap(), b.unwrap()];
        results.sort();
        assert_eq!(results, [false, true], "exactly one caller refreshed");
        assert_eq!(*changes.borrow(), 1);
    }

    #[tokio::test]
    async fn ensure_fresh_after_a_401_refresh_does_not_refresh_again() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 1})))
            .mount(&server)
            .await;
        mount_token(&server, 1).await;
        let (client, _) = client_with(&server, tokens_expiring_at(None));
        let (c1, c2) = (client.clone(), client.clone());
        let server_ref = &server;
        let (got, fresh) = tokio::join!(
            async move { c1.get::<Thing>("tracks/1", &[]).await },
            async move {
                // Start only once the 401 path's refresh is in flight (the
                // token answer is delayed), so it holds the lock.
                let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
                loop {
                    let requests = server_ref.received_requests().await.unwrap();
                    if requests.iter().any(|r| r.url.path() == "/token") {
                        break;
                    }
                    assert!(tokio::time::Instant::now() < deadline, "no refresh started");
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                c2.ensure_fresh(MARGIN).await
            }
        );
        assert_eq!(got.unwrap().value, 1);
        assert!(!fresh.unwrap(), "the waiter saw the 401 path's new token");
    }

    #[tokio::test]
    async fn ensure_fresh_with_a_rejected_refresh_is_unauthorized_and_does_not_bump() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(400).set_body_json(serde_json::json!({
                "error": "invalid_grant"
            })))
            .mount(&server)
            .await;
        let (client, _) = client_with(&server, tokens_expiring_at(None));
        let changes = client.token_changes();
        let err = client.ensure_fresh(MARGIN).await.unwrap_err();
        assert!(matches!(err, Error::Unauthorized), "got {err:?}");
        assert!(!changes.has_changed().unwrap());

        let no_refresh = TokenSet {
            refresh_token: None,
            ..tokens_expiring_at(None)
        };
        let (client, _) = client_with(&server, no_refresh);
        let err = client.ensure_fresh(MARGIN).await.unwrap_err();
        assert!(matches!(err, Error::Unauthorized), "got {err:?}");
    }

    #[tokio::test]
    async fn token_changes_bumps_on_a_401_refresh_and_is_shared_by_clones() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer old"))
            .respond_with(ResponseTemplate::new(401))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/1"))
            .and(header("authorization", "Bearer new"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"value": 1})))
            .mount(&server)
            .await;
        mount_token(&server, 1).await;
        let (client, _) = client_with(&server, tokens());
        let mut changes = client.clone().token_changes();
        assert_eq!(*changes.borrow_and_update(), 0);
        client.get::<Thing>("tracks/1", &[]).await.unwrap();
        assert!(changes.has_changed().unwrap());
        assert_eq!(*changes.borrow_and_update(), 1);
        // A later plain request changes nothing.
        client.get::<Thing>("tracks/1", &[]).await.unwrap();
        assert!(!changes.has_changed().unwrap());
    }

    #[test]
    fn the_live_base_maps_the_connect_queue_to_its_own_host() {
        let live = TidalClient::new(
            reqwest::Client::new(),
            "https://api.tidal.com/v1/",
            "https://auth.tidal.com/v1/oauth2/token",
            session(),
            tokens(),
            Arc::new(MemoryStore::default()),
        );
        assert_eq!(
            live.connect_queue_base_url,
            "https://connectqueue.tidal.com/v1"
        );
        let test = client_at("http://127.0.0.1:9".into());
        assert_eq!(
            test.connect_queue_base_url,
            "http://127.0.0.1:9/connectqueue/v1"
        );
    }

    #[tokio::test]
    async fn a_write_is_not_resent_after_the_request_went_out() {
        let (base, accepted) = flaky_server(usize::MAX);
        let err = client_at(base)
            .post_form("users/1/favorites/tracks", &[("trackIds", "7".to_string())])
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Http(_)), "got {err:?}");
        assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
