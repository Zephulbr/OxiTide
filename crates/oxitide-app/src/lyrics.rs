//! Lyrics fetch + cache: TIDAL legacy first, lrclib fallback (Track 4a spec
//! §5.2, §7, §8). Only confirmed misses are negative-cached; transient
//! failures return `None` for the attempt and stay retryable.
//!
//! A local track (V2-D13) reads its own file first: the embedded lyrics (ID3
//! `USLT`/`SYLT`, Vorbis, MP4), then a sidecar `.lrc` beside the file, and only
//! then asks lrclib by name, as a TIDAL track does after TIDAL. The file is read
//! on the blocking pool, and nothing about it (path, id, hash) leaves the machine.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use oxitide_core::TrackRef;
use oxitide_tidal::client::TidalClient;
use oxitide_tidal::lyrics::TidalLyrics;

use crate::lrc::{parse_lrc, split_plain, LyricLine};

const CACHE_MAX_ENTRIES: usize = 2_000;
const DURATION_TOLERANCE_SECS: f64 = 2.0;
/// How long a local track's "nothing found" answer holds. A confirmed lrclib miss
/// is not final for a file the user can tag or sit a `.lrc` beside, and lrclib's
/// own catalogue grows.
const LOCAL_MISS_TTL_SECS: u64 = 24 * 60 * 60;
/// The most a sidecar `.lrc` may hold. Lyrics are kilobytes; a bigger file is not one.
const SIDECAR_MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsDto {
    pub track_id: TrackRef,
    /// `"tidal"`, `"lrclib"`, or for a local track `"embedded"` (the file's own
    /// tag) or `"file"` (a sidecar `.lrc`).
    pub source: String,
    pub synced: bool,
    pub rtl: bool,
    pub lines: Vec<LyricLine>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LyricsRequest {
    pub track_id: TrackRef,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheEntry {
    fetched_at: u64,
    lyrics: Option<LyricsDto>,
    /// A local track's entry names the file state it was made from (see
    /// [`LocalLyricsFile`]); `None` on a local entry means the file could not be
    /// reached (its drive away) and the entry answers only while that holds. A
    /// TIDAL entry has none, and 1.x files read as `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    stamp: Option<u64>,
}

/// Where a local track's own files are, as the command found them in the index
/// and the drive state. Nothing in it is ever sent anywhere.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalLyricsFile {
    /// The primary copy's path, while its drive is connected.
    pub path: Option<PathBuf>,
    /// Whether the file may hold embedded lyrics: the index's `has_lyrics`, or a
    /// format whose timed frame the flag does not see (MP3's `SYLT`).
    pub may_embed: bool,
    /// The copy's size and modification time as the index holds them, folded
    /// into one number. A tag edit or a replaced file moves it.
    pub copy_stamp: u64,
}

/// What reading a local track's files found.
#[derive(Debug, Default, PartialEq, Eq)]
struct LocalText {
    embedded: Option<String>,
    sidecar: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct DiskCache {
    tracks: HashMap<TrackRef, CacheEntry>,
}

/// `lyrics.json`'s reader: the 1.x bare-number keys and DTO ids read as
/// `tidal:<n>` (V2-D34).
pub(crate) fn parse_file(text: &str) -> Result<DiskCache, String> {
    serde_json::from_str::<DiskCache>(text).map_err(|error| error.to_string())
}

/// The text the service writes for `cache`.
pub(crate) fn encode_file(cache: &DiskCache) -> Result<String, String> {
    serde_json::to_string(cache).map_err(|error| error.to_string())
}

/// `preview`'s entries plus the tracks only `other` has, for the release
/// build's adoption of a preview root (`migrate.rs`, M7-D5).
pub(crate) fn fill_missing(preview: DiskCache, other: DiskCache) -> DiskCache {
    let mut tracks = preview.tracks;
    for (track, entry) in other.tracks {
        tracks.entry(track).or_insert(entry);
    }
    DiskCache { tracks }
}

/// The lrclib record fields this feature reads.
#[derive(Debug, Deserialize)]
struct LrclibRecord {
    #[serde(default, rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(default, rename = "plainLyrics")]
    plain_lyrics: Option<String>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    duration: Option<f64>,
}

enum LyricsOutcome {
    Found(LyricsDto),
    Missing,
    Failed,
}

pub struct LyricsService {
    http: reqwest::Client,
    base_url: String,
    memory: OnceLock<Mutex<HashMap<TrackRef, CacheEntry>>>,
    disk_path: PathBuf,
}

impl LyricsService {
    pub fn new(http: reqwest::Client, lrclib_url: impl Into<String>, disk_path: PathBuf) -> Self {
        if let Some(parent) = disk_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        Self {
            http,
            base_url: lrclib_url.into().trim_end_matches('/').to_string(),
            memory: OnceLock::new(),
            disk_path,
        }
    }

    /// The entry map, read from disk on first use so startup never parses it.
    fn memory(&self) -> &Mutex<HashMap<TrackRef, CacheEntry>> {
        self.memory.get_or_init(|| {
            let memory = std::fs::read_to_string(&self.disk_path)
                .ok()
                .and_then(|text| parse_file(&text).ok())
                .map(|cache| cache.tracks)
                .unwrap_or_default();
            Mutex::new(memory)
        })
    }

    /// A TIDAL track's lyrics. Any other ref has none here: a local track's go
    /// through [`LyricsService::get_local`], which needs its files, and a source
    /// this build has no lyrics for is not an error.
    pub async fn get(&self, client: &TidalClient, req: &LyricsRequest) -> Option<LyricsDto> {
        if !req.track_id.is_source("tidal") {
            return None;
        }
        if let Some(entry) = self.memory().lock().unwrap().get(&req.track_id) {
            return entry.lyrics.clone();
        }
        match self.fetch(client, req).await {
            LyricsOutcome::Found(dto) => {
                self.store(req.track_id.clone(), Some(dto.clone()), None);
                Some(dto)
            }
            LyricsOutcome::Missing => {
                self.store(req.track_id.clone(), None, None);
                None
            }
            LyricsOutcome::Failed => None, // transient: retry on a later attempt
        }
    }

    /// A local track's lyrics (V2-D13): the file's embedded lyrics, then a sidecar
    /// `.lrc`, then lrclib by name. The files are read on the blocking pool, only
    /// when there is something to read, and the answer is cached against the file's
    /// state, so a tag edit or a new sidecar is seen at once. A "nothing found"
    /// is kept for a day, never forever, and never recorded as a miss while the
    /// drive is away (the file could not be asked).
    pub async fn get_local(&self, req: &LyricsRequest, file: LocalLyricsFile) -> Option<LyricsDto> {
        if !req.track_id.is_source("local") {
            return None;
        }
        let file = Arc::new(file);
        let stamp = {
            let file = Arc::clone(&file);
            blocking(move || local_stamp(&file)).await.flatten()
        };
        if let Some(cached) = self.local_cached(&req.track_id, stamp) {
            return cached;
        }
        let text = {
            let file = Arc::clone(&file);
            blocking(move || read_local(&file))
                .await
                .unwrap_or_default()
        };
        if let Some(dto) = dto_from_local(&req.track_id, text) {
            self.store(req.track_id.clone(), Some(dto.clone()), stamp);
            return Some(dto);
        }
        match self.lrclib_exact(req).await {
            LyricsOutcome::Found(dto) => {
                self.store(req.track_id.clone(), Some(dto.clone()), stamp);
                Some(dto)
            }
            LyricsOutcome::Missing => {
                // A drive that is away says nothing about the file, so no miss is
                // recorded for it: the next ask, with the drive back, reads it.
                if stamp.is_some() {
                    self.store(req.track_id.clone(), None, stamp);
                }
                None
            }
            LyricsOutcome::Failed => None,
        }
    }

    /// The cached answer for a local track, when it still holds: the file is in the
    /// state the entry was made from (or unreachable, as it was then), and a
    /// "nothing found" is under a day old.
    fn local_cached(&self, track: &TrackRef, stamp: Option<u64>) -> Option<Option<LyricsDto>> {
        let memory = self.memory().lock().unwrap();
        let entry = memory.get(track)?;
        let same_state = match (entry.stamp, stamp) {
            (Some(was), Some(now)) => was == now,
            // Asked while the file cannot be reached: what was found stands.
            (_, None) => true,
            (None, Some(_)) => false,
        };
        if !same_state {
            return None;
        }
        if entry.lyrics.is_none()
            && now_secs().saturating_sub(entry.fetched_at) >= LOCAL_MISS_TTL_SECS
        {
            return None;
        }
        Some(entry.lyrics.clone())
    }

    async fn fetch(&self, client: &TidalClient, req: &LyricsRequest) -> LyricsOutcome {
        let Some(tidal_id) = req.track_id.tidal_id() else {
            return LyricsOutcome::Missing;
        };
        match client.track_lyrics(tidal_id).await {
            Ok(Some(raw)) => {
                if let Some(dto) = dto_from_tidal(req.track_id.clone(), raw) {
                    return LyricsOutcome::Found(dto);
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!("tidal lyrics failed for {}: {error}", req.track_id),
        }
        self.lrclib_exact(req).await
    }

    async fn lrclib_exact(&self, req: &LyricsRequest) -> LyricsOutcome {
        let mut params: Vec<(&str, String)> = vec![
            ("track_name", req.title.clone()),
            ("artist_name", req.artist.clone()),
            ("duration", req.duration_secs.to_string()),
        ];
        if let Some(album) = req.album.as_deref().filter(|album| !album.is_empty()) {
            params.push(("album_name", album.to_string()));
        }
        match self.get_json::<LrclibRecord>("api/get", &params).await {
            Ok(Some(record)) => match dto_from_lrclib(req.track_id.clone(), record) {
                Some(dto) => LyricsOutcome::Found(dto),
                None => LyricsOutcome::Missing,
            },
            Ok(None) => self.lrclib_search(req).await,
            Err(()) => LyricsOutcome::Failed,
        }
    }

    async fn lrclib_search(&self, req: &LyricsRequest) -> LyricsOutcome {
        let params = vec![
            ("track_name", req.title.clone()),
            ("artist_name", req.artist.clone()),
        ];
        match self
            .get_json::<Vec<LrclibRecord>>("api/search", &params)
            .await
        {
            Ok(Some(records)) => {
                let want = req.duration_secs as f64;
                let found = records.into_iter().find(|record| {
                    !record.instrumental
                        && record
                            .duration
                            .map(|duration| (duration - want).abs() <= DURATION_TOLERANCE_SECS)
                            .unwrap_or(false)
                });
                match found.and_then(|record| dto_from_lrclib(req.track_id.clone(), record)) {
                    Some(dto) => LyricsOutcome::Found(dto),
                    None => LyricsOutcome::Missing,
                }
            }
            Ok(None) => LyricsOutcome::Missing,
            Err(()) => LyricsOutcome::Failed,
        }
    }

    /// GET a JSON body, retrying once after a `429`'s `Retry-After`.
    /// `Ok(None)` is a 404; `Err(())` is any other failure.
    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        params: &[(&str, String)],
    ) -> Result<Option<T>, ()> {
        for attempt in 0..2 {
            let response = self
                .http
                .get(format!("{}/{}", self.base_url, path))
                .header(
                    reqwest::header::USER_AGENT,
                    format!(
                        "{}/{}",
                        crate::identity::PRODUCT_NAME,
                        env!("CARGO_PKG_VERSION")
                    ),
                )
                .query(params)
                .send()
                .await
                .map_err(|error| {
                    tracing::warn!("lrclib request failed: {error}");
                })?;
            if response.status() == reqwest::StatusCode::TOO_MANY_REQUESTS && attempt == 0 {
                tokio::time::sleep(retry_after(&response)).await;
                continue;
            }
            let status = response.status();
            if status.is_success() {
                return response.json::<T>().await.map(Some).map_err(|error| {
                    tracing::warn!("lrclib decode failed: {error}");
                });
            }
            if status == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            tracing::warn!("lrclib returned {status}");
            return Err(());
        }
        Err(())
    }

    fn store(&self, track_id: TrackRef, lyrics: Option<LyricsDto>, stamp: Option<u64>) {
        self.memory().lock().unwrap().insert(
            track_id,
            CacheEntry {
                fetched_at: now_secs(),
                lyrics,
                stamp,
            },
        );
        self.save_disk();
    }

    fn save_disk(&self) {
        let cache = {
            let mut memory = self.memory().lock().unwrap();
            if memory.len() > CACHE_MAX_ENTRIES {
                let mut entries: Vec<(TrackRef, CacheEntry)> = memory.drain().collect();
                entries.sort_by_key(|entry| std::cmp::Reverse(entry.1.fetched_at));
                entries.truncate(CACHE_MAX_ENTRIES);
                memory.extend(entries);
            }
            DiskCache {
                tracks: memory.clone(),
            }
        };
        let Ok(text) = encode_file(&cache) else {
            return;
        };
        let tmp = self.disk_path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &self.disk_path);
        }
    }
}

/// True when at least one line carries visible text; a synced body of only
/// timestamps (or metadata) is a miss, not an empty panel.
fn has_text(lines: &[LyricLine]) -> bool {
    lines.iter().any(|line| !line.text.trim().is_empty())
}

fn dto_from_tidal(track_id: TrackRef, raw: TidalLyrics) -> Option<LyricsDto> {
    let rtl = raw.right_to_left;
    if !raw.subtitles.trim().is_empty() {
        let lines = parse_lrc(&raw.subtitles);
        if has_text(&lines) {
            return Some(LyricsDto {
                track_id,
                source: "tidal".into(),
                synced: true,
                rtl,
                lines,
            });
        }
    }
    if !raw.lyrics.trim().is_empty() {
        let lines = split_plain(&raw.lyrics);
        if has_text(&lines) {
            return Some(LyricsDto {
                track_id,
                source: "tidal".into(),
                synced: false,
                rtl,
                lines,
            });
        }
    }
    None
}

fn dto_from_lrclib(track_id: TrackRef, record: LrclibRecord) -> Option<LyricsDto> {
    if record.instrumental {
        return None;
    }
    if let Some(synced) = record.synced_lyrics.as_deref() {
        let lines = parse_lrc(synced);
        if has_text(&lines) {
            return Some(LyricsDto {
                track_id,
                source: "lrclib".into(),
                synced: true,
                rtl: false,
                lines,
            });
        }
    }
    let plain = record.plain_lyrics.as_deref()?;
    if plain.trim().is_empty() {
        return None;
    }
    let lines = split_plain(plain);
    if !has_text(&lines) {
        return None;
    }
    Some(LyricsDto {
        track_id,
        source: "lrclib".into(),
        synced: false,
        rtl: false,
        lines,
    })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Runs `work` on the blocking pool; `None` when the task did not finish.
async fn blocking<T, F>(work: F) -> Option<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(work).await.ok()
}

/// One number from the parts, stable across runs and Rust versions (FNV-1a), so a
/// stamp written to `lyrics.json` still compares equal after a restart.
fn mix(parts: &[u64]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for byte in part.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

/// The sidecar `.lrc` beside `audio`: same stem, `lrc` in either case. A file,
/// not a folder or a link to one.
fn sidecar_for(audio: &Path) -> Option<PathBuf> {
    ["lrc", "LRC"]
        .into_iter()
        .map(|extension| audio.with_extension(extension))
        .find(|candidate| {
            std::fs::symlink_metadata(candidate)
                .map(|meta| meta.is_file())
                .unwrap_or(false)
        })
}

/// The state of a local track's files as one number, or `None` when the audio
/// file cannot be reached (its drive is away, or the file is gone). Looks at the
/// audio file's presence and the sidecar's size and time. Blocking.
fn local_stamp(file: &LocalLyricsFile) -> Option<u64> {
    let path = file.path.as_deref()?;
    if !std::fs::metadata(path)
        .map(|meta| meta.is_file())
        .unwrap_or(false)
    {
        return None;
    }
    let sidecar = sidecar_for(path)
        .and_then(|sidecar| std::fs::metadata(sidecar).ok())
        .map(|meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_nanos() as u64);
            (meta.len(), modified)
        });
    Some(mix(&[
        file.copy_stamp,
        u64::from(file.may_embed),
        sidecar.is_some().into(),
        sidecar.map_or(0, |(len, _)| len),
        sidecar.map_or(0, |(_, modified)| modified),
    ]))
}

/// Reads what a local track's files hold: the embedded text (only when the file
/// may have some) and the sidecar. Blocking, and never logs a path or a value.
fn read_local(file: &LocalLyricsFile) -> LocalText {
    let Some(path) = file.path.as_deref() else {
        return LocalText::default();
    };
    let embedded = if file.may_embed {
        match oxitide_local::embedded_lyrics::read_embedded_lyrics(path) {
            Ok(text) => text,
            Err(error) => {
                tracing::warn!("a local track's embedded lyrics could not be read: {error}");
                None
            }
        }
    } else {
        None
    };
    let sidecar = sidecar_for(path).and_then(|sidecar| read_sidecar(&sidecar));
    LocalText { embedded, sidecar }
}

/// A sidecar's text: UTF-8 (a byte order mark is dropped, a bad byte becomes
/// U+FFFD), at most `SIDECAR_MAX_BYTES`.
fn read_sidecar(path: &Path) -> Option<String> {
    use std::io::Read;
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(SIDECAR_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > SIDECAR_MAX_BYTES {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(text.trim_start_matches('\u{feff}').to_owned())
}

/// Lines from a local text: LRC when it carries timestamps and words, else plain.
fn lines_from_text(text: &str) -> Option<(bool, Vec<LyricLine>)> {
    let timed = parse_lrc(text);
    if has_text(&timed) {
        return Some((true, timed));
    }
    let plain = split_plain(text);
    has_text(&plain).then_some((false, plain))
}

fn dto_from_local(track_id: &TrackRef, text: LocalText) -> Option<LyricsDto> {
    for (source, text) in [("embedded", text.embedded), ("file", text.sidecar)] {
        let Some((synced, lines)) = text.as_deref().and_then(lines_from_text) else {
            continue;
        };
        return Some(LyricsDto {
            track_id: track_id.clone(),
            source: source.into(),
            synced,
            rtl: false,
            lines,
        });
    }
    None
}

fn retry_after(response: &reqwest::Response) -> std::time::Duration {
    response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map(|secs| std::time::Duration::from_secs(secs.min(5)))
        .unwrap_or(std::time::Duration::from_secs(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_tidal::auth::SessionInfo;
    use oxitide_tidal::token_store::{MemoryStore, TokenSet};
    use std::sync::Arc;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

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

    fn request(track_id: u64) -> LyricsRequest {
        LyricsRequest {
            track_id: TrackRef::tidal(track_id),
            title: "The Chain".into(),
            artist: "Fleetwood Mac".into(),
            album: Some("Rumours".into()),
            duration_secs: 271,
        }
    }

    fn synced_body(text: &str) -> serde_json::Value {
        serde_json::json!({
            "syncedLyrics": text,
            "plainLyrics": "plain fallback",
            "instrumental": false,
            "duration": 271
        })
    }

    fn temp_dir() -> std::path::PathBuf {
        use std::sync::atomic::{AtomicU32, Ordering};
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "oxitide-lyrics-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_lyrics(path: &std::path::Path, track_id: u64, text: &str) {
        let entry = serde_json::json!({
            "tracks": {
                track_id.to_string(): {
                    "fetched_at": 1,
                    "lyrics": {
                        "track_id": track_id,
                        "source": "tidal",
                        "synced": true,
                        "rtl": false,
                        "lines": [{ "time_ms": 1, "text": text, "words": [] }]
                    }
                }
            }
        });
        std::fs::write(path, entry.to_string()).unwrap();
    }

    /// The constructor must not parse lyrics.json; the first use loads what is
    /// on disk *at that moment*.
    #[tokio::test]
    async fn disk_entries_load_lazily_on_first_use() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let path = dir.join("lyrics.json");
        write_lyrics(&path, 7, "old");
        let service = LyricsService::new(reqwest::Client::new(), lrclib.uri(), path.clone());
        write_lyrics(&path, 7, "new");
        let got = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(got.track_id, TrackRef::tidal(7));
        assert_eq!(got.lines[0].text, "new");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 1.x keyed the map and the DTO by the bare number; 2.0 writes `tidal:<n>`
    /// and still reads the old form (V2-D34).
    #[tokio::test]
    async fn lyrics_are_written_with_ref_keys_and_read_from_the_1x_numbers() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7, "lyrics": "plain", "subtitles": ""
            })))
            .mount(&tidal)
            .await;
        Mock::given(method("GET"))
            .and(path("/tracks/8/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 8, "lyrics": "eight", "subtitles": ""
            })))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        let dir = temp_dir();
        let path = dir.join("lyrics.json");
        write_lyrics(&path, 7, "old");
        let service = LyricsService::new(reqwest::Client::new(), lrclib.uri(), path.clone());
        let cached = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .expect("1.x entry");
        assert_eq!(cached.track_id, TrackRef::tidal(7));
        assert_eq!(cached.lines[0].text, "old");

        // A fresh track fetches and persists the 2.0 form.
        service
            .get(&tidal_client(&tidal), &request(8))
            .await
            .expect("tidal hit");
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            written["tracks"]["tidal:7"]["lyrics"]["track_id"],
            "tidal:7"
        );
        assert_eq!(
            written["tracks"]["tidal:8"]["lyrics"]["track_id"],
            "tidal:8"
        );
        assert!(written["tracks"].get("7").is_none());

        // The written file is what a fresh service reads back (no HTTP).
        let restarted =
            LyricsService::new(reqwest::Client::new(), "http://127.0.0.1:1", path.clone());
        let reloaded = restarted
            .get(&tidal_client(&tidal), &request(8))
            .await
            .expect("cached after restart");
        assert_eq!(reloaded.track_id, TrackRef::tidal(8));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `get` is TIDAL's lookup: a local track's lyrics go through `get_local`, which
    /// needs its files, and a source with no lyrics here (a third one) has none and
    /// the request never leaves the machine.
    #[tokio::test]
    async fn a_non_tidal_ref_has_no_lyrics_and_makes_no_request() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        for source in ["local", "jellyfin"] {
            let other = LyricsRequest {
                track_id: TrackRef::new(source, "f3k9a").unwrap(),
                ..request(7)
            };
            assert_eq!(service.get(&tidal_client(&tidal), &other).await, None);
        }
        // A source that has no lyrics at all gets none from `get_local` either.
        let third = LyricsRequest {
            track_id: TrackRef::new("jellyfin", "f3k9a").unwrap(),
            ..request(7)
        };
        assert_eq!(
            service.get_local(&third, LocalLyricsFile::default()).await,
            None
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn tidal_hit_is_parsed_and_cached() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7,
                "lyrics": "plain",
                "subtitles": "[00:01.00] synced line",
                "lyricsProvider": "TIDAL",
                "isRightToLeft": false
            })))
            .expect(1)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let client = tidal_client(&tidal);
        let first = service.get(&client, &request(7)).await.unwrap();
        let second = service.get(&client, &request(7)).await.unwrap();
        assert_eq!(first, second);
        assert_eq!(first.source, "tidal");
        assert!(first.synced);
        assert_eq!(first.lines[0].time_ms, Some(1_000));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn unsynced_tidal_lyrics_map_to_plain_lines() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7, "lyrics": "one\ntwo", "subtitles": ""
            })))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.source, "tidal");
        assert!(!dto.synced);
        assert_eq!(dto.lines.len(), 2);
        assert_eq!(dto.lines[0].time_ms, None);
        assert_eq!(dto.lines[0].text, "one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn timestamp_only_tidal_lyrics_fall_back_to_lrclib() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7, "lyrics": "", "subtitles": "[00:01.00]"
            })))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(synced_body("[00:02.00] real words")),
            )
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.source, "lrclib");
        assert_eq!(dto.lines[0].text, "real words");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn timestamp_only_lrclib_synced_falls_back_to_plain() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "syncedLyrics": "[00:01.00]", "plainLyrics": "plain words",
                "instrumental": false, "duration": 271
            })))
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert!(!dto.synced);
        assert_eq!(dto.lines[0].text, "plain words");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn negative_cache_survives_a_restart() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&lrclib)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .expect(1)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let client = tidal_client(&tidal);
        let first = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        assert_eq!(first.get(&client, &request(7)).await, None);
        let second = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        assert_eq!(second.get(&client, &request(7)).await, None);
        drop(tidal);
        drop(lrclib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn empty_tidal_lyrics_fall_back_to_lrclib() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7, "lyrics": "", "subtitles": ""
            })))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(synced_body("[00:02.00] from lrclib")),
            )
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.source, "lrclib");
        assert_eq!(dto.lines[0].text, "from lrclib");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn tidal_error_falls_through_to_lrclib() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(200).set_body_json(synced_body("[00:01.00] hi")))
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.source, "lrclib");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn exact_miss_searches_and_filters_by_duration() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&lrclib)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
                {"syncedLyrics": "[00:01.00] wrong", "instrumental": false, "duration": 100.0},
                {"syncedLyrics": "[00:02.00] right", "instrumental": false, "duration": 271.0}
            ])))
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.lines[0].text, "right");
        assert_eq!(dto.lines[0].time_ms, Some(2_000));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn instrumental_exact_record_is_a_confirmed_miss() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "syncedLyrics": null, "plainLyrics": null, "instrumental": true, "duration": 271
            })))
            .mount(&lrclib)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/search"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!([synced_body("[00:01.00] good")])),
            )
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        // A search hit would return lyrics; an instrumental exact match must not search.
        assert_eq!(service.get(&tidal_client(&tidal), &request(7)).await, None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn confirmed_miss_is_negative_cached() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(404))
            .expect(1)
            .mount(&lrclib)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .expect(1)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let client = tidal_client(&tidal);
        assert_eq!(service.get(&client, &request(7)).await, None);
        assert_eq!(service.get(&client, &request(7)).await, None);
        drop(tidal);
        drop(lrclib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn lrclib_failure_is_not_cached() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .expect(2)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(500))
            .expect(2)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let client = tidal_client(&tidal);
        assert_eq!(service.get(&client, &request(7)).await, None);
        assert_eq!(service.get(&client, &request(7)).await, None);
        drop(tidal);
        drop(lrclib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn lrclib_429_retries_once_after_retry_after() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        let attempts = Arc::new(AtomicUsize::new(0));
        let responder = {
            let attempts = attempts.clone();
            move |_req: &wiremock::Request| {
                if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
                    ResponseTemplate::new(429).insert_header("retry-after", "0")
                } else {
                    ResponseTemplate::new(200).set_body_json(synced_body("[00:01.00] hello"))
                }
            }
        };
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(responder)
            .expect(2)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let dto = service
            .get(&tidal_client(&tidal), &request(7))
            .await
            .unwrap();
        assert_eq!(dto.source, "lrclib");
        assert_eq!(dto.lines[0].time_ms, Some(1_000));
        drop(lrclib);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn disk_cache_survives_a_restart() {
        let tidal = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/tracks/7/lyrics"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "trackId": 7, "lyrics": "", "subtitles": "[00:01.00] synced"
            })))
            .expect(1)
            .mount(&tidal)
            .await;
        let lrclib = MockServer::start().await;
        let dir = temp_dir();
        let client = tidal_client(&tidal);
        let first_service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let first = first_service.get(&client, &request(7)).await.unwrap();
        let second_service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let second = second_service.get(&client, &request(7)).await.unwrap();
        assert_eq!(first, second);
        drop(tidal);
        let _ = std::fs::remove_dir_all(dir);
    }

    // ---- local tracks (V2-D13) ----

    fn local_request() -> LyricsRequest {
        LyricsRequest {
            track_id: TrackRef::new("local", "f3k9a").unwrap(),
            ..request(7)
        }
    }

    const LRC: &str = "[00:01.00]embedded words\n[00:04.00]second line";

    /// A copy of the committed FLAC fixture whose tag holds `lyrics` (or none).
    fn local_flac(dir: &Path, lyrics: Option<&str>) -> PathBuf {
        use lofty::config::WriteOptions;
        use lofty::file::TaggedFileExt;
        use lofty::tag::{ItemKey, Tag, TagExt};
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../oxitide-local/tests/fixtures/tone-a.flac");
        let path = dir.join("song.flac");
        std::fs::copy(source, &path).unwrap();
        let file = lofty::read_from_path(&path).unwrap();
        let mut tag = Tag::new(file.primary_tag_type());
        if let Some(lyrics) = lyrics {
            assert!(tag.insert_text(ItemKey::Lyrics, lyrics.to_owned()));
        }
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
        path
    }

    fn file_at(path: &Path, stamp: u64) -> LocalLyricsFile {
        LocalLyricsFile {
            path: Some(path.to_path_buf()),
            may_embed: true,
            copy_stamp: stamp,
        }
    }

    /// A lrclib that answers nothing: any request is a failure of the test.
    async fn silent_lrclib() -> MockServer {
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&lrclib)
            .await;
        lrclib
    }

    #[tokio::test]
    async fn embedded_lyrics_come_first_synced_or_plain_and_nothing_is_requested() {
        let lrclib = silent_lrclib().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let synced = local_flac(&dir, Some(LRC));
        let dto = service
            .get_local(&local_request(), file_at(&synced, 1))
            .await
            .unwrap();
        assert_eq!(dto.source, "embedded");
        assert!(dto.synced);
        assert_eq!(dto.track_id, local_request().track_id);
        assert_eq!(dto.lines[0].time_ms, Some(1_000));
        assert_eq!(dto.lines[0].text, "embedded words");

        let plain = local_flac(&dir, Some("one\ntwo"));
        let dto = service
            .get_local(&local_request(), file_at(&plain, 2))
            .await
            .unwrap();
        assert_eq!((dto.source.as_str(), dto.synced), ("embedded", false));
        assert_eq!(dto.lines.len(), 2);
        assert_eq!(dto.lines[1].text, "two");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_sidecar_lrc_follows_the_embedded_lyrics_and_beats_lrclib() {
        let lrclib = silent_lrclib().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let audio = local_flac(&dir, None);
        // A BOM and a bad byte do not break it; the stem is the audio file's.
        std::fs::write(
            dir.join("song.lrc"),
            b"\xef\xbb\xbf[ti:Song]\n[00:02.50]from the sidecar\n[00:06.00]more \xff words",
        )
        .unwrap();
        let dto = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(dto.source, "file");
        assert!(dto.synced);
        assert_eq!(dto.lines[0].text, "from the sidecar");
        assert_eq!(dto.lines[0].time_ms, Some(2_500));

        // With embedded lyrics too, the embedded ones win.
        let both = temp_dir();
        let audio = local_flac(&both, Some(LRC));
        std::fs::write(both.join("song.lrc"), "[00:02.50]sidecar").unwrap();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            both.join("lyrics.json"),
        );
        let dto = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(dto.source, "embedded");

        // A sidecar without timestamps is plain text; an empty or oversized one is none.
        let odd = temp_dir();
        let audio = local_flac(&odd, None);
        std::fs::write(odd.join("song.lrc"), "just words\nno stamps").unwrap();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            odd.join("lyrics.json"),
        );
        let dto = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!((dto.source.as_str(), dto.synced), ("file", false));
        for dir in [dir, both, odd] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test]
    async fn without_files_lrclib_is_asked_by_name_and_only_by_name() {
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(synced_body("[00:02.00] from lrclib")),
            )
            .expect(1)
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let audio = local_flac(&dir, None);
        let dto = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(dto.source, "lrclib");
        assert_eq!(dto.lines[0].text, "from lrclib");

        // The whole request: four name and duration parameters, no path, no id, no hash.
        let requests = lrclib.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        let mut keys: Vec<String> = requests[0]
            .url
            .query_pairs()
            .map(|(key, _)| key.into_owned())
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            ["album_name", "artist_name", "duration", "track_name"]
        );
        let sent = format!("{} {:?}", requests[0].url, requests[0].headers);
        for private in ["local:", "f3k9a", "song", "oxitide-lyrics", "flac"] {
            assert!(!sent.contains(private), "{private} leaked: {sent}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_cached_answer_is_dropped_when_the_file_changes_or_a_sidecar_appears() {
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let audio = local_flac(&dir, Some("[00:01.00]old words"));
        let first = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(first.lines[0].text, "old words");

        // The same state answers from the cache, even with the tag changed under it.
        let retagged = local_flac(&dir, Some("[00:01.00]new words"));
        assert_eq!(retagged, audio);
        let cached = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(cached.lines[0].text, "old words");
        // A moved modification time (T38's write, a rescan) is a new state.
        let fresh = service
            .get_local(&local_request(), file_at(&audio, 2))
            .await
            .unwrap();
        assert_eq!(fresh.lines[0].text, "new words");

        // A miss is cached for the state it was made from, and a new sidecar ends it.
        let bare = temp_dir();
        let audio = local_flac(&bare, None);
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            bare.join("lyrics.json"),
        );
        assert_eq!(
            service
                .get_local(&local_request(), file_at(&audio, 1))
                .await,
            None
        );
        assert_eq!(
            lrclib.received_requests().await.unwrap().len(),
            2,
            "get, then search"
        );
        assert_eq!(
            service
                .get_local(&local_request(), file_at(&audio, 1))
                .await,
            None
        );
        assert_eq!(
            lrclib.received_requests().await.unwrap().len(),
            2,
            "the cached miss asks nobody"
        );
        std::fs::write(bare.join("song.lrc"), "[00:01.00]just added").unwrap();
        let found = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        assert_eq!(found.source, "file");
        for dir in [dir, bare] {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[tokio::test]
    async fn a_local_miss_is_not_kept_forever_nor_recorded_while_the_drive_is_away() {
        let lrclib = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/api/get"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&lrclib)
            .await;
        Mock::given(method("GET"))
            .and(path("/api/search"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([])))
            .mount(&lrclib)
            .await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        // Drive away: asked every time, nothing recorded.
        let away = LocalLyricsFile {
            path: None,
            may_embed: true,
            copy_stamp: 1,
        };
        for _ in 0..2 {
            assert_eq!(
                service.get_local(&local_request(), away.clone()).await,
                None
            );
        }
        assert_eq!(lrclib.received_requests().await.unwrap().len(), 4);
        assert!(!service
            .memory()
            .lock()
            .unwrap()
            .contains_key(&local_request().track_id));

        // A miss older than a day is asked again.
        let audio = local_flac(&dir, None);
        let present = file_at(&audio, 1);
        assert_eq!(
            service.get_local(&local_request(), present.clone()).await,
            None
        );
        let asked = lrclib.received_requests().await.unwrap().len();
        service
            .memory()
            .lock()
            .unwrap()
            .get_mut(&local_request().track_id)
            .unwrap()
            .fetched_at -= LOCAL_MISS_TTL_SECS + 1;
        assert_eq!(service.get_local(&local_request(), present).await, None);
        assert_eq!(
            lrclib.received_requests().await.unwrap().len(),
            asked + 2,
            "asked again: get, then search"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn what_was_found_still_answers_while_the_drive_is_away() {
        let lrclib = silent_lrclib().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let audio = local_flac(&dir, Some(LRC));
        let found = service
            .get_local(&local_request(), file_at(&audio, 1))
            .await
            .unwrap();
        let away = LocalLyricsFile {
            path: None,
            may_embed: true,
            copy_stamp: 1,
        };
        assert_eq!(service.get_local(&local_request(), away).await, Some(found));
        // The entry survives a restart as a stamp, never a path.
        let written = std::fs::read_to_string(dir.join("lyrics.json")).unwrap();
        assert!(written.contains("\"stamp\""), "{written}");
        assert!(!written.contains("song.flac"), "{written}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_stamp_moves_with_the_copy_the_sidecar_and_the_embed_flag() {
        let dir = temp_dir();
        let audio = local_flac(&dir, None);
        let base = file_at(&audio, 1);
        let stamp = |file: &LocalLyricsFile| local_stamp(file).unwrap();
        let plain = stamp(&base);
        assert_eq!(plain, stamp(&base), "stable");
        assert_ne!(plain, stamp(&file_at(&audio, 2)));
        assert_ne!(
            plain,
            stamp(&LocalLyricsFile {
                may_embed: false,
                ..base.clone()
            })
        );
        std::fs::write(dir.join("song.lrc"), "[00:01.00]x").unwrap();
        let with_sidecar = stamp(&base);
        assert_ne!(plain, with_sidecar);
        std::fs::write(dir.join("song.lrc"), "[00:01.00]xyz").unwrap();
        assert_ne!(with_sidecar, stamp(&base), "an edited sidecar");
        // No drive, or no file: no stamp at all.
        assert_eq!(local_stamp(&LocalLyricsFile::default()), None);
        assert_eq!(local_stamp(&file_at(&dir.join("gone.flac"), 1)), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn pruning_keeps_the_newest_entries() {
        let lrclib = MockServer::start().await;
        let dir = temp_dir();
        let service = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        {
            let mut memory = service.memory().lock().unwrap();
            for id in 0..=2_000u64 {
                memory.insert(
                    TrackRef::tidal(id),
                    CacheEntry {
                        fetched_at: id,
                        lyrics: None,
                        stamp: None,
                    },
                );
            }
        }
        service.save_disk();
        let reloaded = LyricsService::new(
            reqwest::Client::new(),
            lrclib.uri(),
            dir.join("lyrics.json"),
        );
        let memory = reloaded.memory().lock().unwrap();
        assert_eq!(memory.len(), 2_000);
        assert!(!memory.contains_key(&TrackRef::tidal(0)));
        assert!(memory.contains_key(&TrackRef::tidal(2_000)));
        drop(memory);
        let _ = std::fs::remove_dir_all(dir);
    }
}
