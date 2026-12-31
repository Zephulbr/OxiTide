//! Content-blocking flags (spec §6.5): `explicit` observed from v1 Track
//! DTOs, `ai` fetched from the public OpenAPI, cached in memory and in
//! `cache/track_flags.json`. Every failure is fail-open (QoL-D11).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_tidal::client::TidalClient;
use oxitide_tidal::flags::TrackFlags;
use oxitide_tidal::Error;
use serde::{Deserialize, Serialize};

use crate::config::{default_cache_dir, ContentConfig};

pub const TRACK_FLAGS_VERSION: u32 = 1;
pub const TRACK_FLAGS_MAX_ENTRIES: usize = 2_000;
/// Ids per public-OpenAPI request (spec §6.5).
pub const TRACK_FLAGS_BATCH: usize = 20;
/// The longest a play waits for the flags of the song it starts with. The UI
/// uses the same limit (`trackFlags.svelte.ts`).
pub const START_CHECK: Duration = Duration::from_secs(1);
/// Ids a sweep looks up and saves at a time, after its first request.
const SWEEP_BATCH: usize = 5 * TRACK_FLAGS_BATCH;

/// One cached entry. `fetched_at == 0` means no OpenAPI lookup has succeeded
/// for this id yet (an explicit-only observation), so a later enrich still
/// fetches it; a successful fetch stores the timestamp even when `ai` is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackFlagEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai: Option<bool>,
    #[serde(default)]
    pub fetched_at: u64,
}

/// True when the active filters hide this track. Unknown values never block.
pub fn is_blocked(explicit: Option<bool>, ai: Option<bool>, content: &ContentConfig) -> bool {
    (content.block_explicit && explicit == Some(true)) || (content.block_ai && ai == Some(true))
}

/// Which queue action a Settings toggle change should trigger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterAction {
    Noop,
    Clear,
    Prune,
}

/// The explicit toggle clears the queue (official parity); the AI toggle only
/// prunes blocked items, even when explicit blocking is also on.
pub fn filter_action(scope: &str, content: &ContentConfig) -> FilterAction {
    match scope {
        "explicit" if content.block_explicit => FilterAction::Clear,
        "explicit" => FilterAction::Noop,
        "ai" if content.block_ai => FilterAction::Prune,
        "ai" => FilterAction::Noop,
        _ => FilterAction::Noop,
    }
}

/// Index of the original `start` track inside the kept list, or the position
/// of the next kept track, clamped to the last kept item.
pub fn remap_start(ids: &[u64], kept: &[u64], start: usize) -> usize {
    if kept.is_empty() || start >= ids.len() {
        return 0;
    }
    if let Some(index) = kept.iter().position(|id| *id == ids[start]) {
        return index;
    }
    let before = ids[..start].iter().filter(|id| kept.contains(id)).count();
    before.min(kept.len() - 1)
}

/// `%APPDATA%\OxiTide\config\cache\track_flags.json`.
pub fn track_flags_path() -> Option<PathBuf> {
    default_cache_dir().map(|dir| dir.join("track_flags.json"))
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct DiskCache {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    tracks: HashMap<String, TrackFlagEntry>,
}

/// Flag cache with a lazy, version-gated disk file. Reads are cheap; writes
/// happen only after successful enrichment batches.
pub struct TrackFlagsStore {
    memory: RwLock<HashMap<u64, TrackFlagEntry>>,
    loaded: AtomicBool,
    path: Option<PathBuf>,
}

impl TrackFlagsStore {
    pub fn start(path: Option<PathBuf>) -> Self {
        Self {
            memory: RwLock::new(HashMap::new()),
            loaded: AtomicBool::new(false),
            path,
        }
    }

    fn ensure_loaded(&self) {
        if self.loaded.swap(true, Ordering::SeqCst) {
            return;
        }
        let Some(path) = self.path.as_ref() else {
            return;
        };
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let Ok(cache) = serde_json::from_str::<DiskCache>(&text) else {
            return;
        };
        if cache.version != TRACK_FLAGS_VERSION {
            return;
        }
        let mut memory = self.memory.write().unwrap();
        for (key, entry) in cache.tracks {
            if let Ok(id) = key.parse::<u64>() {
                memory.insert(id, entry);
            }
        }
    }

    pub fn get(&self, track_id: u64) -> Option<TrackFlagEntry> {
        self.ensure_loaded();
        self.memory.read().unwrap().get(&track_id).copied()
    }

    /// Cached entries for `ids`, in input order; unknown ids are omitted.
    pub fn known(&self, ids: &[u64]) -> Vec<(u64, TrackFlagEntry)> {
        self.ensure_loaded();
        let memory = self.memory.read().unwrap();
        ids.iter()
            .filter_map(|id| memory.get(id).map(|entry| (*id, *entry)))
            .collect()
    }

    /// Record the v1 `explicit` observation. New entries keep `fetched_at = 0`
    /// so a later enrichment still runs.
    pub fn record_explicit(&self, track_id: u64, explicit: bool) {
        self.ensure_loaded();
        let mut memory = self.memory.write().unwrap();
        let entry = memory.entry(track_id).or_insert(TrackFlagEntry {
            explicit: None,
            ai: None,
            fetched_at: 0,
        });
        entry.explicit = Some(explicit);
    }

    /// Fetch unknown ids in batches of `TRACK_FLAGS_BATCH`, merge results, and
    /// persist once. Auth errors surface; every other failure stops fetching
    /// quietly and returns the known flags (fail open).
    pub async fn enrich(
        &self,
        client: &TidalClient,
        ids: &[u64],
    ) -> Result<Vec<(u64, TrackFlagEntry)>, Error> {
        self.ensure_loaded();
        let missing: Vec<u64> = {
            let memory = self.memory.read().unwrap();
            ids.iter()
                .copied()
                .filter(|id| memory.get(id).is_none_or(|entry| entry.fetched_at == 0))
                .collect()
        };
        let mut fetched = false;
        for chunk in missing.chunks(TRACK_FLAGS_BATCH) {
            match client.track_flags(chunk).await {
                Ok(rows) => {
                    self.insert_rows(rows);
                    // Ids the API omitted are still "fetched": negative-cache
                    // them so scrolls do not re-request the same batch forever.
                    self.mark_fetched(chunk);
                    fetched = true;
                }
                Err(Error::Unauthorized) => return Err(Error::Unauthorized),
                Err(error) => {
                    tracing::warn!("track flags lookup failed: {error}");
                    break;
                }
            }
        }
        if fetched {
            self.save();
        }
        Ok(self.known(ids))
    }

    /// Whether every id has been looked up.
    fn checked(&self, ids: &[u64]) -> bool {
        self.ensure_loaded();
        let memory = self.memory.read().unwrap();
        ids.iter()
            .all(|id| memory.get(id).is_some_and(|entry| entry.fetched_at > 0))
    }

    /// The tracks among `ids` that the active filters hide, as far as known.
    pub fn blocked(&self, ids: &[u64], content: &ContentConfig) -> HashSet<u64> {
        self.known(ids)
            .into_iter()
            .filter(|(_, entry)| is_blocked(entry.explicit, entry.ai, content))
            .map(|(id, _)| id)
            .collect()
    }

    /// What a play waits for (issue #136): the flags of the song it starts
    /// with, unless they are known, and of the ones after it that fit the
    /// same request. A lookup slower than `START_CHECK` is given up; `sweep`
    /// checks the queue once it plays.
    pub async fn check_start(
        &self,
        client: &TidalClient,
        ids: &[u64],
        start: usize,
    ) -> Result<(), Error> {
        let start = start.min(ids.len().saturating_sub(1));
        let end = ids.len().min(start + TRACK_FLAGS_BATCH);
        let window = &ids[start..end];
        if window.is_empty() || self.checked(&window[..1]) {
            return Ok(());
        }
        match tokio::time::timeout(START_CHECK, self.enrich(client, window)).await {
            Ok(result) => result.map(drop),
            Err(_) => {
                tracing::warn!("track flags lookup is slow; playing before it answers");
                Ok(())
            }
        }
    }

    /// Look up a playing queue's flags in the background, in the order given,
    /// and hand each batch's blocked tracks to `remove` (false ends the
    /// sweep). It also ends when TIDAL cannot be asked: unknown flags never
    /// block, and the next play tries again.
    pub async fn sweep(
        &self,
        client: &TidalClient,
        ids: &[u64],
        content: &ContentConfig,
        mut remove: impl FnMut(HashSet<u64>) -> bool,
    ) {
        // The songs about to play come first, one request on their own.
        let (first, rest) = ids.split_at(ids.len().min(TRACK_FLAGS_BATCH));
        for batch in std::iter::once(first).chain(rest.chunks(SWEEP_BATCH)) {
            if self.enrich(client, batch).await.is_err() {
                return;
            }
            let blocked = self.blocked(batch, content);
            if !blocked.is_empty() && !remove(blocked) {
                return;
            }
            if !self.checked(batch) {
                return;
            }
        }
    }

    /// Stamp `fetched_at` for ids the API did not return, preserving any
    /// observed flags.
    fn mark_fetched(&self, ids: &[u64]) {
        let now = now_secs();
        let mut memory = self.memory.write().unwrap();
        for id in ids {
            let entry = memory.entry(*id).or_insert(TrackFlagEntry {
                explicit: None,
                ai: None,
                fetched_at: 0,
            });
            entry.fetched_at = now;
        }
    }

    fn insert_rows(&self, rows: Vec<(u64, TrackFlags)>) {
        let now = now_secs();
        let mut memory = self.memory.write().unwrap();
        for (id, flags) in rows {
            let entry = memory.entry(id).or_insert(TrackFlagEntry {
                explicit: None,
                ai: None,
                fetched_at: 0,
            });
            if flags.explicit.is_some() {
                entry.explicit = flags.explicit;
            }
            if flags.ai.is_some() {
                entry.ai = flags.ai;
            }
            entry.fetched_at = now;
        }
    }

    fn save(&self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        // Only the file is capped: memory keeps every id for the rest of the
        // session, or a list longer than the cap would be looked up again on
        // each play (issue #136).
        let mut newest = self.memory.read().unwrap().clone();
        prune(&mut newest);
        let cache = DiskCache {
            version: TRACK_FLAGS_VERSION,
            tracks: newest
                .iter()
                .map(|(id, entry)| (id.to_string(), *entry))
                .collect(),
        };
        let Ok(text) = serde_json::to_string(&cache) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, text)
            .and_then(|_| std::fs::rename(&tmp, path))
            .is_err()
        {
            tracing::warn!("failed to save track flags at {}", path.display());
        }
    }
}

/// Drop the oldest `fetched_at` entries until the cap is met.
fn prune(map: &mut HashMap<u64, TrackFlagEntry>) {
    if map.len() <= TRACK_FLAGS_MAX_ENTRIES {
        return;
    }
    let mut by_age: Vec<(u64, u64)> = map
        .iter()
        .map(|(id, entry)| (*id, entry.fetched_at))
        .collect();
    by_age.sort_by_key(|(_, fetched_at)| *fetched_at);
    for (id, _) in by_age {
        if map.len() <= TRACK_FLAGS_MAX_ENTRIES {
            break;
        }
        map.remove(&id);
    }
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxitide_tidal::auth::SessionInfo;
    use oxitide_tidal::token_store::{MemoryStore, TokenSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::sync::Arc;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, Request, ResponseTemplate};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_dir() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxitide-flags-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn client(server: &MockServer) -> TidalClient {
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

    /// Answers every /openapi/v2/tracks request with one resource per
    /// requested id; `ai` is true for even ids, explicit for all.
    fn flag_responder(requests: Arc<AtomicUsize>) -> impl Fn(&Request) -> ResponseTemplate {
        move |req: &Request| {
            requests.fetch_add(1, Ordering::SeqCst);
            let ids: Vec<u64> = req
                .url
                .query_pairs()
                .filter(|(key, _)| key == "filter[id]")
                .map(|(_, value)| value.parse().unwrap())
                .collect();
            let data: Vec<_> = ids
                .iter()
                .map(|id| {
                    serde_json::json!({
                        "id": id.to_string(),
                        "type": "tracks",
                        "attributes": {"explicit": true, "ai": id % 2 == 0}
                    })
                })
                .collect();
            ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": data}))
        }
    }

    #[test]
    fn is_blocked_respects_each_toggle_and_fails_open() {
        let content = ContentConfig {
            block_explicit: true,
            block_ai: false,
            ..Default::default()
        };
        assert!(is_blocked(Some(true), Some(true), &content));
        assert!(!is_blocked(None, Some(true), &content));
        assert!(!is_blocked(Some(false), Some(false), &content));

        let ai_only = ContentConfig {
            block_explicit: false,
            block_ai: true,
            ..Default::default()
        };
        assert!(is_blocked(Some(true), Some(true), &ai_only));
        assert!(!is_blocked(Some(true), None, &ai_only));

        let off = ContentConfig::default();
        assert!(!is_blocked(Some(true), Some(true), &off));
    }

    #[test]
    fn remap_start_follows_the_original_track_or_the_next_kept_one() {
        assert_eq!(remap_start(&[1, 2, 3], &[1, 2, 3], 2), 2);
        assert_eq!(remap_start(&[1, 2, 3], &[2, 3], 0), 0);
        assert_eq!(remap_start(&[1, 2, 3], &[1, 3], 1), 1);
        assert_eq!(remap_start(&[1, 2, 3], &[1, 2], 2), 1);
        assert_eq!(remap_start(&[1, 2, 3], &[1], 2), 0);
        assert_eq!(remap_start(&[1, 2], &[1], 99), 0);
    }

    #[tokio::test]
    async fn enrich_batches_in_twenties_and_caches() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(flag_responder(requests.clone()))
            .mount(&server)
            .await;
        let dir = temp_dir();
        let store = TrackFlagsStore::start(Some(dir.join("track_flags.json")));
        let ids: Vec<u64> = (1..=45).collect();

        let entries = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(entries.len(), 45);
        assert_eq!(store.get(2).unwrap().ai, Some(true));
        assert_eq!(store.get(1).unwrap().ai, Some(false));

        let again = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(
            requests.load(Ordering::SeqCst),
            3,
            "cached flags were refetched"
        );
        assert_eq!(again.len(), 45);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Issue #136: saving used to trim the flags in memory to the disk cap, so
    /// a list longer than that was looked up again on every play.
    #[tokio::test]
    async fn a_list_past_the_disk_cap_is_looked_up_once() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(flag_responder(requests.clone()))
            .mount(&server)
            .await;
        let dir = temp_dir();
        let file = dir.join("track_flags.json");
        let store = TrackFlagsStore::start(Some(file.clone()));
        let count = TRACK_FLAGS_MAX_ENTRIES + 500;
        let ids: Vec<u64> = (1..=count as u64).collect();

        let first = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(first.len(), count);
        let asked = requests.load(Ordering::SeqCst);
        assert_eq!(asked, count / TRACK_FLAGS_BATCH);
        let again = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(again.len(), count);
        assert_eq!(requests.load(Ordering::SeqCst), asked, "looked up again");

        let saved: DiskCache =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(saved.tracks.len(), TRACK_FLAGS_MAX_ENTRIES);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_play_waits_for_one_request_and_none_when_its_song_is_known() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(flag_responder(requests.clone()))
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let client = client(&server);
        let ids: Vec<u64> = (1..=1_000).collect();
        store.check_start(&client, &ids, 499).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert!(store.checked(&ids[499..519]));
        store.check_start(&client, &ids, 505).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1, "its song was known");
        // The last song, a start past the end, and an empty list.
        store.check_start(&client, &ids, 5_000).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        assert!(store.checked(&[1_000]));
        store.check_start(&client, &[], 0).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_play_gives_up_on_a_slow_lookup() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let started = std::time::Instant::now();
        store
            .check_start(&client(&server), &[1, 2], 0)
            .await
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!store.checked(&[1]), "it stays to be looked up");
    }

    #[tokio::test]
    async fn a_sweep_checks_the_whole_queue_and_reports_what_is_blocked() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(flag_responder(requests.clone()))
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let client = client(&server);
        let content = ContentConfig {
            block_ai: true,
            ..Default::default()
        };
        let ids: Vec<u64> = (1..=250).collect();
        let mut batches: Vec<HashSet<u64>> = Vec::new();
        store
            .sweep(&client, &ids, &content, |blocked| {
                batches.push(blocked);
                true
            })
            .await;
        let first: HashSet<u64> = (1..=20).filter(|id| id % 2 == 0).collect();
        assert_eq!(batches[0], first, "the songs about to play come first");
        let all: HashSet<u64> = batches.into_iter().flatten().collect();
        assert_eq!(all, (1..=250).filter(|id| id % 2 == 0).collect());

        // The player is gone: nothing more is asked.
        let store = TrackFlagsStore::start(None);
        requests.store(0, Ordering::SeqCst);
        store.sweep(&client, &ids, &content, |_| false).await;
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_sweep_stops_when_tidal_limits_requests() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(move |_: &Request| {
                counter.fetch_add(1, Ordering::SeqCst);
                ResponseTemplate::new(429)
            })
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let ids: Vec<u64> = (1..=1_000).collect();
        let content = ContentConfig {
            block_ai: true,
            ..Default::default()
        };
        store
            .sweep(&client(&server), &ids, &content, |_| true)
            .await;
        assert_eq!(requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn enrich_fails_open_on_server_error() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let out = store.enrich(&client(&server), &[1, 2]).await.unwrap();
        assert!(out.is_empty());
        assert!(store.get(1).is_none());
    }

    #[tokio::test]
    async fn enrich_marks_omitted_ids_as_fetched_and_does_not_refetch() {
        let server = MockServer::start().await;
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        Mock::given(method("GET"))
            .and(path("/openapi/v2/tracks"))
            .respond_with(move |_req: &Request| {
                counter.fetch_add(1, Ordering::SeqCst);
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"data": []}))
            })
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);

        let entries = store.enrich(&client(&server), &[1, 2]).await.unwrap();
        assert_eq!(entries.len(), 2, "omitted ids still get a cached entry");
        assert!(entries.iter().all(|(_, entry)| entry.fetched_at > 0));

        let again = store.enrich(&client(&server), &[1, 2]).await.unwrap();
        assert_eq!(again.len(), 2);
        assert_eq!(
            requests.load(Ordering::SeqCst),
            1,
            "fetched ids were refetched"
        );
    }

    #[test]
    fn record_explicit_merges_without_clobbering_ai() {
        let store = TrackFlagsStore::start(None);
        store.record_explicit(1, false);
        assert_eq!(store.get(1).unwrap().explicit, Some(false));
        store.record_explicit(1, true);
        assert_eq!(store.get(1).unwrap().explicit, Some(true));
    }

    #[test]
    fn disk_cache_round_trips_and_version_mismatch_is_discarded() {
        let dir = temp_dir();
        let path = dir.join("track_flags.json");
        {
            let store = TrackFlagsStore::start(Some(path.clone()));
            store.record_explicit(5, true);
            let entry = TrackFlagEntry {
                explicit: Some(true),
                ai: Some(true),
                fetched_at: 9,
            };
            *store.memory.write().unwrap() = [(5, entry)].into_iter().collect();
            store.save();
        }
        let loaded = TrackFlagsStore::start(Some(path.clone()));
        let entry = loaded.get(5).expect("entry");
        assert_eq!(entry.explicit, Some(true));
        assert_eq!(entry.ai, Some(true));

        std::fs::write(&path, r#"{"version":99,"tracks":{"5":{"ai":true}}}"#).unwrap();
        let stale = TrackFlagsStore::start(Some(path));
        assert!(stale.get(5).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_keeps_the_newest_by_fetched_at() {
        let mut map: HashMap<u64, TrackFlagEntry> = HashMap::new();
        for id in 0..(TRACK_FLAGS_MAX_ENTRIES as u64 + 10) {
            map.insert(
                id,
                TrackFlagEntry {
                    explicit: None,
                    ai: Some(false),
                    fetched_at: id,
                },
            );
        }
        prune(&mut map);
        assert_eq!(map.len(), TRACK_FLAGS_MAX_ENTRIES);
        assert!(!map.contains_key(&0));
        assert!(map.contains_key(&u64::try_from(TRACK_FLAGS_MAX_ENTRIES).unwrap()));
    }

    #[test]
    fn filter_action_scopes_the_clear_to_the_explicit_toggle() {
        let both = ContentConfig {
            block_explicit: true,
            block_ai: true,
            ..Default::default()
        };
        assert_eq!(filter_action("ai", &both), FilterAction::Prune);
        assert_eq!(filter_action("explicit", &both), FilterAction::Clear);

        let ai_only = ContentConfig {
            block_explicit: false,
            block_ai: true,
            ..Default::default()
        };
        assert_eq!(filter_action("ai", &ai_only), FilterAction::Prune);
        assert_eq!(filter_action("explicit", &ai_only), FilterAction::Noop);

        let off = ContentConfig::default();
        assert_eq!(filter_action("ai", &off), FilterAction::Noop);
        assert_eq!(filter_action("explicit", &off), FilterAction::Noop);
        assert_eq!(filter_action("bogus", &both), FilterAction::Noop);
    }
}
