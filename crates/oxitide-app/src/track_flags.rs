//! Content-blocking flags (spec §6.5): `explicit` observed from v1 Track
//! DTOs, `ai` fetched from the public OpenAPI, cached in memory and in
//! `cache/track_flags.json`. Every failure is fail-open (QoL-D11).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use oxitide_core::TrackRef;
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
/// of the next kept track, clamped to the last kept item. Ids are compared by
/// value, so the TIDAL-only commands pass numbers and the shared queue passes
/// refs.
pub fn remap_start<T: PartialEq>(ids: &[T], kept: &[T], start: usize) -> usize {
    if kept.is_empty() || start >= ids.len() {
        return 0;
    }
    if let Some(index) = kept.iter().position(|id| *id == ids[start]) {
        return index;
    }
    let before = ids[..start].iter().filter(|id| kept.contains(id)).count();
    before.min(kept.len() - 1)
}

/// The backstop for the commands that take ready-made queue items (`play_tracks`,
/// `queue_add`, `queue_play_next`, `queue_insert`): drops a local track the
/// filters hide, and moves `start` the way [`remap_start`] does. Only `local:`
/// refs are judged here, from the explicit flag their rows noted (so no query
/// and no fetch); every other ref passes as it did before. Unknown flags never
/// block. The list is returned as it came when nothing is dropped.
pub fn drop_blocked_local<T>(
    items: Vec<T>,
    start: usize,
    track_of: impl Fn(&T) -> &TrackRef,
    store: Option<&TrackFlagsStore>,
    content: &ContentConfig,
) -> (Vec<T>, usize) {
    let Some(store) = store.filter(|_| content.block_explicit) else {
        return (items, start);
    };
    let blocked: Vec<bool> = items
        .iter()
        .map(|item| {
            let track = track_of(item);
            track.is_source("local")
                && is_blocked(
                    store.get(track).and_then(|entry| entry.explicit),
                    None,
                    content,
                )
        })
        .collect();
    if !blocked.contains(&true) {
        return (items, start);
    }
    let positions: Vec<usize> = (0..items.len()).collect();
    let kept_positions: Vec<usize> = positions
        .iter()
        .copied()
        .filter(|position| !blocked[*position])
        .collect();
    let start = remap_start(&positions, &kept_positions, start);
    let kept = items
        .into_iter()
        .zip(blocked)
        .filter(|(_, blocked)| !*blocked)
        .map(|(item, _)| item)
        .collect();
    (kept, start)
}

/// `<config dir>/cache/track_flags.json`.
pub fn track_flags_path() -> Option<PathBuf> {
    default_cache_dir().map(|dir| dir.join("track_flags.json"))
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct DiskCache {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    tracks: HashMap<TrackRef, TrackFlagEntry>,
}

/// `track_flags.json`'s reader: the 1.x bare-number keys read as `tidal:<n>`
/// (V2-D34); another version does not read.
pub(crate) fn parse_file(text: &str) -> Result<DiskCache, String> {
    let cache = serde_json::from_str::<DiskCache>(text).map_err(|error| error.to_string())?;
    if cache.version != TRACK_FLAGS_VERSION {
        return Err(format!("unsupported version {}", cache.version));
    }
    Ok(cache)
}

/// The text the store writes for `cache`.
pub(crate) fn encode_file(cache: &DiskCache) -> Result<String, String> {
    serde_json::to_string(cache).map_err(|error| error.to_string())
}

/// Both files' entries, for the release build's adoption of a preview root
/// (`migrate.rs`, M7-D2). A track both know takes the entry fetched later
/// (`preview`'s on a tie), and a flag that entry lacks comes from the other.
pub(crate) fn union(preview: DiskCache, other: DiskCache) -> DiskCache {
    let mut tracks = preview.tracks;
    for (track, theirs) in other.tracks {
        match tracks.get_mut(&track) {
            None => {
                tracks.insert(track, theirs);
            }
            Some(ours) => {
                let (newer, older) = if theirs.fetched_at > ours.fetched_at {
                    (theirs, *ours)
                } else {
                    (*ours, theirs)
                };
                *ours = TrackFlagEntry {
                    explicit: newer.explicit.or(older.explicit),
                    ai: newer.ai.or(older.ai),
                    fetched_at: newer.fetched_at,
                };
            }
        }
    }
    DiskCache {
        version: TRACK_FLAGS_VERSION,
        tracks,
    }
}

/// Flag cache with a lazy, version-gated disk file. Reads are cheap; writes
/// happen only after successful enrichment batches.
pub struct TrackFlagsStore {
    memory: RwLock<HashMap<TrackRef, TrackFlagEntry>>,
    /// The explicit flags of local tracks, noted as their index rows are read
    /// (`record_local_explicit`). Memory only: the index holds the truth, and a
    /// local flag is never written to `track_flags.json`.
    local: RwLock<HashMap<TrackRef, bool>>,
    loaded: AtomicBool,
    path: Option<PathBuf>,
}

/// Most local flags held at once. A library read notes a page at a time; past
/// the cap the map starts over, and the next read of a row notes it again.
pub const LOCAL_FLAGS_MAX_ENTRIES: usize = 100_000;

impl TrackFlagsStore {
    pub fn start(path: Option<PathBuf>) -> Self {
        Self {
            memory: RwLock::new(HashMap::new()),
            local: RwLock::new(HashMap::new()),
            loaded: AtomicBool::new(false),
            path,
        }
    }

    /// Note what the index says about local tracks' explicit flags, from rows a
    /// read just returned (`None` is "the file says nothing"). A local track has
    /// no AI flag, and nothing is fetched for one: the flag is the file's own
    /// tag, already in the row. Any other source's ref is ignored.
    pub fn record_local_explicit<'a>(
        &self,
        rows: impl IntoIterator<Item = (&'a TrackRef, Option<bool>)>,
    ) {
        let mut local = self.local.write().unwrap();
        for (track, explicit) in rows {
            if !track.is_source("local") {
                continue;
            }
            match explicit {
                Some(explicit) => {
                    if local.len() >= LOCAL_FLAGS_MAX_ENTRIES && !local.contains_key(track) {
                        local.clear();
                    }
                    local.insert(track.clone(), explicit);
                }
                None => {
                    local.remove(track);
                }
            }
        }
    }

    fn local_entry(&self, track: &TrackRef) -> Option<TrackFlagEntry> {
        if !track.is_source("local") {
            return None;
        }
        let explicit = *self.local.read().unwrap().get(track)?;
        Some(TrackFlagEntry {
            explicit: Some(explicit),
            ai: None,
            fetched_at: 0,
        })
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
        let Ok(cache) = parse_file(&text) else {
            return;
        };
        let mut memory = self.memory.write().unwrap();
        for (track, entry) in cache.tracks {
            // TIDAL's own flag data; other sources get no flags until V2-D25's
            // capability exists.
            if track.is_source("tidal") {
                memory.insert(track, entry);
            }
        }
    }

    pub fn get(&self, track_id: &TrackRef) -> Option<TrackFlagEntry> {
        if let Some(entry) = self.local_entry(track_id) {
            return Some(entry);
        }
        self.ensure_loaded();
        self.memory.read().unwrap().get(track_id).copied()
    }

    /// Cached entries for `ids`, in input order; unknown ids are omitted. A
    /// local track answers from the flags its rows noted, with no fetch.
    pub fn known(&self, ids: &[TrackRef]) -> Vec<(TrackRef, TrackFlagEntry)> {
        self.ensure_loaded();
        let memory = self.memory.read().unwrap();
        ids.iter()
            .filter_map(|id| {
                memory
                    .get(id)
                    .copied()
                    .or_else(|| self.local_entry(id))
                    .map(|entry| (id.clone(), entry))
            })
            .collect()
    }

    /// Record the v1 `explicit` observation. New entries keep `fetched_at = 0`
    /// so a later enrichment still runs. Flags are TIDAL-only data, so another
    /// source's ref is ignored rather than stored.
    pub fn record_explicit(&self, track_id: TrackRef, explicit: bool) {
        if !track_id.is_source("tidal") {
            return;
        }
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
    /// quietly and returns the known flags (fail open). Only TIDAL refs can be
    /// fetched; ids from another source stay unknown.
    pub async fn enrich(
        &self,
        client: &TidalClient,
        ids: &[TrackRef],
    ) -> Result<Vec<(TrackRef, TrackFlagEntry)>, Error> {
        self.ensure_loaded();
        let missing: Vec<(TrackRef, u64)> = {
            let memory = self.memory.read().unwrap();
            ids.iter()
                .filter_map(|track| track.tidal_id().map(|id| (track.clone(), id)))
                .filter(|(track, _)| memory.get(track).is_none_or(|entry| entry.fetched_at == 0))
                .collect()
        };
        let mut fetched = false;
        for chunk in missing.chunks(TRACK_FLAGS_BATCH) {
            let numbers: Vec<u64> = chunk.iter().map(|(_, id)| *id).collect();
            match client.track_flags(&numbers).await {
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

    /// Whether nothing among `ids` is left to look up: only a TIDAL track's
    /// flags are fetched.
    fn checked(&self, ids: &[TrackRef]) -> bool {
        self.ensure_loaded();
        let memory = self.memory.read().unwrap();
        ids.iter()
            .filter(|id| id.is_source("tidal"))
            .all(|id| memory.get(id).is_some_and(|entry| entry.fetched_at > 0))
    }

    /// The tracks among `ids` that the active filters hide, as far as known.
    pub fn blocked(&self, ids: &[TrackRef], content: &ContentConfig) -> HashSet<TrackRef> {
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
        ids: &[TrackRef],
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
        ids: &[TrackRef],
        content: &ContentConfig,
        mut remove: impl FnMut(HashSet<TrackRef>) -> bool,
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
    fn mark_fetched(&self, ids: &[(TrackRef, u64)]) {
        let now = now_secs();
        let mut memory = self.memory.write().unwrap();
        for (track, _) in ids {
            let entry = memory.entry(track.clone()).or_insert(TrackFlagEntry {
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
            let entry = memory.entry(TrackRef::tidal(id)).or_insert(TrackFlagEntry {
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
            tracks: newest,
        };
        let Ok(text) = encode_file(&cache) else {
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
fn prune(map: &mut HashMap<TrackRef, TrackFlagEntry>) {
    if map.len() <= TRACK_FLAGS_MAX_ENTRIES {
        return;
    }
    let mut by_age: Vec<(TrackRef, u64)> = map
        .iter()
        .map(|(id, entry)| (id.clone(), entry.fetched_at))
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

    fn local(id: &str) -> TrackRef {
        TrackRef::new("local", id).unwrap()
    }

    /// V2-D13: a local track's flag is the file's own tag, noted from the rows a
    /// read returned. It answers from memory, never reaches the disk file, and
    /// never fetches anything.
    #[test]
    fn a_local_tracks_explicit_flag_comes_from_its_noted_row_and_never_the_disk() {
        let dir = temp_dir();
        let path = dir.join("track_flags.json");
        let store = TrackFlagsStore::start(Some(path.clone()));
        let (loud, clean, silent) = (local("loud"), local("clean"), local("silent"));
        store.record_local_explicit([(&loud, Some(true)), (&clean, Some(false)), (&silent, None)]);
        // A TIDAL ref is not a local flag's to set.
        let tidal = TrackRef::tidal(9);
        store.record_local_explicit([(&tidal, Some(true))]);
        assert_eq!(store.get(&loud).unwrap().explicit, Some(true));
        assert_eq!(
            store.get(&loud).unwrap().ai,
            None,
            "no AI flag for a local file"
        );
        assert_eq!(store.get(&clean).unwrap().explicit, Some(false));
        assert_eq!(store.get(&silent), None, "the file says nothing: unknown");
        assert_eq!(store.get(&tidal), None);
        let known = store.known(&[silent.clone(), loud.clone(), clean.clone()]);
        assert_eq!(
            known
                .iter()
                .map(|(track, entry)| (track.clone(), entry.explicit))
                .collect::<Vec<_>>(),
            vec![(loud.clone(), Some(true)), (clean.clone(), Some(false))]
        );
        // A tag edit that clears the flag clears the answer.
        store.record_local_explicit([(&loud, None)]);
        assert_eq!(store.get(&loud), None);
        // Nothing local is written to the flags file.
        store.record_explicit(TrackRef::tidal(1), true);
        store.save();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(!written.contains("local:"), "{written}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_local_track_is_never_fetched_for() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let store = TrackFlagsStore::start(None);
        let track = local("loud");
        store.record_local_explicit([(&track, Some(true))]);
        let known = store
            .enrich(&client(&server), std::slice::from_ref(&track))
            .await
            .unwrap();
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].1.explicit, Some(true));
    }

    #[test]
    fn explicit_local_tracks_are_dropped_only_with_block_explicit_on() {
        let store = TrackFlagsStore::start(None);
        let (a, b, c) = (local("a"), local("b"), local("c"));
        store.record_local_explicit([(&a, Some(false)), (&b, Some(true)), (&c, Some(false))]);
        let tidal = TrackRef::tidal(5);
        store.record_explicit(tidal.clone(), true);
        let items = || vec![a.clone(), b.clone(), c.clone(), tidal.clone()];
        let on = ContentConfig {
            block_explicit: true,
            block_ai: false,
            ..Default::default()
        };
        let (kept, start) = drop_blocked_local(items(), 1, |t| t, Some(&store), &on);
        // `b` (the start) is dropped, so the start moves to the next kept track; the
        // explicit TIDAL track is not judged here (its UI and commands do that).
        assert_eq!(kept, vec![a.clone(), c.clone(), tidal.clone()]);
        assert_eq!(start, 1);
        let (kept, start) = drop_blocked_local(items(), 2, |t| t, Some(&store), &on);
        assert_eq!((kept.len(), start), (3, 1), "the start follows its track");
        // Off: the list goes through as it came, and so does an unknown flag.
        let off = ContentConfig {
            block_explicit: false,
            block_ai: true,
            ..Default::default()
        };
        assert_eq!(
            drop_blocked_local(items(), 1, |t| t, Some(&store), &off).0,
            items()
        );
        let unknown = vec![local("never-read")];
        assert_eq!(
            drop_blocked_local(unknown.clone(), 0, |t| t, Some(&store), &on).0,
            unknown
        );
        assert_eq!(drop_blocked_local(items(), 1, |t| t, None, &on).0, items());
        // Everything hidden leaves nothing; the command refuses that.
        let all = vec![b.clone()];
        assert!(drop_blocked_local(all, 0, |t| t, Some(&store), &on)
            .0
            .is_empty());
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
        let ids: Vec<TrackRef> = (1..=45).map(TrackRef::tidal).collect();

        let entries = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 3);
        assert_eq!(entries.len(), 45);
        assert_eq!(store.get(&TrackRef::tidal(2)).unwrap().ai, Some(true));
        assert_eq!(store.get(&TrackRef::tidal(1)).unwrap().ai, Some(false));

        let again = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(
            requests.load(Ordering::SeqCst),
            3,
            "cached flags were refetched"
        );
        assert_eq!(again.len(), 45);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn refs(ids: impl IntoIterator<Item = u64>) -> Vec<TrackRef> {
        ids.into_iter().map(TrackRef::tidal).collect()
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
        let ids = refs(1..=count as u64);

        let first = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(first.len(), count);
        let asked = requests.load(Ordering::SeqCst);
        assert_eq!(asked, count / TRACK_FLAGS_BATCH);
        let again = store.enrich(&client(&server), &ids).await.unwrap();
        assert_eq!(again.len(), count);
        assert_eq!(requests.load(Ordering::SeqCst), asked, "looked up again");

        let saved = parse_file(&std::fs::read_to_string(&file).unwrap()).unwrap();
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
        let ids = refs(1..=1_000);
        store.check_start(&client, &ids, 499).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1);
        assert!(store.checked(&ids[499..519]));
        store.check_start(&client, &ids, 505).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 1, "its song was known");
        // The last song, a start past the end, and an empty list.
        store.check_start(&client, &ids, 5_000).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        assert!(store.checked(&refs([1_000])));
        store.check_start(&client, &[], 0).await.unwrap();
        assert_eq!(requests.load(Ordering::SeqCst), 2);
        // A local file has nothing to look up, so it never waits for TIDAL.
        let mixed = [local("first"), TrackRef::tidal(2_000)];
        store.check_start(&client, &mixed, 0).await.unwrap();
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
            .check_start(&client(&server), &refs([1, 2]), 0)
            .await
            .unwrap();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(!store.checked(&refs([1])), "it stays to be looked up");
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
        // Local files in the queue do not end the sweep as "not looked up".
        let mut ids = refs(1..=250);
        ids.insert(3, local("between"));
        ids.push(local("last"));
        let mut batches: Vec<HashSet<TrackRef>> = Vec::new();
        store
            .sweep(&client, &ids, &content, |blocked| {
                batches.push(blocked);
                true
            })
            .await;
        let even = |ids: std::ops::RangeInclusive<u64>| -> HashSet<TrackRef> {
            refs(ids.filter(|id| id % 2 == 0)).into_iter().collect()
        };
        assert_eq!(
            batches[0],
            even(1..=19),
            "the songs about to play come first"
        );
        let all: HashSet<TrackRef> = batches.into_iter().flatten().collect();
        assert_eq!(all, even(1..=250));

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
        let content = ContentConfig {
            block_ai: true,
            ..Default::default()
        };
        store
            .sweep(&client(&server), &refs(1..=1_000), &content, |_| true)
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
        let out = store
            .enrich(&client(&server), &[TrackRef::tidal(1), TrackRef::tidal(2)])
            .await
            .unwrap();
        assert!(out.is_empty());
        assert!(store.get(&TrackRef::tidal(1)).is_none());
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

        let entries = store
            .enrich(&client(&server), &[TrackRef::tidal(1), TrackRef::tidal(2)])
            .await
            .unwrap();
        assert_eq!(entries.len(), 2, "omitted ids still get a cached entry");
        assert!(entries.iter().all(|(_, entry)| entry.fetched_at > 0));

        let again = store
            .enrich(&client(&server), &[TrackRef::tidal(1), TrackRef::tidal(2)])
            .await
            .unwrap();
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
        store.record_explicit(TrackRef::tidal(1), false);
        assert_eq!(
            store.get(&TrackRef::tidal(1)).unwrap().explicit,
            Some(false)
        );
        store.record_explicit(TrackRef::tidal(1), true);
        assert_eq!(store.get(&TrackRef::tidal(1)).unwrap().explicit, Some(true));
    }

    #[test]
    fn disk_cache_round_trips_and_version_mismatch_is_discarded() {
        let dir = temp_dir();
        let path = dir.join("track_flags.json");
        {
            let store = TrackFlagsStore::start(Some(path.clone()));
            store.record_explicit(TrackRef::tidal(5), true);
            let entry = TrackFlagEntry {
                explicit: Some(true),
                ai: Some(true),
                fetched_at: 9,
            };
            *store.memory.write().unwrap() = [(TrackRef::tidal(5), entry)].into_iter().collect();
            store.save();
        }
        let loaded = TrackFlagsStore::start(Some(path.clone()));
        let entry = loaded.get(&TrackRef::tidal(5)).expect("entry");
        assert_eq!(entry.explicit, Some(true));
        assert_eq!(entry.ai, Some(true));

        std::fs::write(&path, r#"{"version":99,"tracks":{"5":{"ai":true}}}"#).unwrap();
        let stale = TrackFlagsStore::start(Some(path));
        assert!(stale.get(&TrackRef::tidal(5)).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The 1.x file keys tracks by the bare decimal id; 2.0 writes `tidal:<n>`
    /// and reads both (V2-D34). Non-TIDAL keys are not this store's data.
    #[test]
    fn the_1x_numeric_keys_load_and_are_rewritten_as_refs() {
        let dir = temp_dir();
        let path = dir.join("track_flags.json");
        std::fs::write(
            &path,
            r#"{"version":1,"tracks":{"5":{"explicit":true,"ai":false,"fetched_at":9},"local:abc":{"explicit":true,"fetched_at":1}}}"#,
        )
        .unwrap();
        let store = TrackFlagsStore::start(Some(path.clone()));
        let entry = store.get(&TrackRef::tidal(5)).expect("1.x numeric key");
        assert_eq!(
            (entry.explicit, entry.ai, entry.fetched_at),
            (Some(true), Some(false), 9)
        );
        assert!(
            store.get(&TrackRef::new("local", "abc").unwrap()).is_none(),
            "only TIDAL data is kept"
        );
        store.record_explicit(TrackRef::new("local", "abc").unwrap(), true);

        store.save();
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["version"], TRACK_FLAGS_VERSION);
        assert_eq!(written["tracks"]["tidal:5"]["explicit"], true);
        assert!(written["tracks"].get("5").is_none());
        assert!(written["tracks"].get("local:abc").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn prune_keeps_the_newest_by_fetched_at() {
        let mut map: HashMap<TrackRef, TrackFlagEntry> = HashMap::new();
        for id in 0..(TRACK_FLAGS_MAX_ENTRIES as u64 + 10) {
            map.insert(
                TrackRef::tidal(id),
                TrackFlagEntry {
                    explicit: None,
                    ai: Some(false),
                    fetched_at: id,
                },
            );
        }
        prune(&mut map);
        assert_eq!(map.len(), TRACK_FLAGS_MAX_ENTRIES);
        assert!(!map.contains_key(&TrackRef::tidal(0)));
        assert!(map.contains_key(&TrackRef::tidal(
            u64::try_from(TRACK_FLAGS_MAX_ENTRIES).unwrap()
        )));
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
