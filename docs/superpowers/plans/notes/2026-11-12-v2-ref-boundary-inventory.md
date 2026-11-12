# V2 ref boundary inventory (2026-11-12)

**Status:** Inventory for T9/T10; verified against commit `3d2e999` (the T6 landing
on `main`, worktree `t3-3c62fb69`). Nothing here was inferred from a grep line
alone: every row was read in the file named next to it. Line numbers are that
commit's.

Scope: every place a track, album, artist, playlist or artwork id crosses a
boundary today, classified by V2-D20 (shared surfaces use refs; TIDAL-only pages
and catalog commands keep TIDAL's numeric ids and build refs at the boundary)
and V2-D26 (TIDAL commands keep their names and DTOs; the phone remote mirrors
`invoke`).

Classification key:

- **SHARED** — V2-D20 says this must become a ref.
- **TIDAL-ONLY** — stays a TIDAL numeric id (or TIDAL UUID/hex id) because only
  TIDAL's own pages, catalog commands or server-side writes use it.
- **MIXED** — one part is shared, one part is TIDAL-only; the row says which.

Two facts about the starting point matter for every section:

1. `stored_ref.rs` already writes 1.x `session.json` / `history.jsonl` ids as
   `"tidal:<n>"` and `artist_refs` as `{ "ref": "tidal:<n>", "name": … }`
   (`crates/oxitide-app/src/stored_ref.rs:43-116`). **Nothing else** uses that
   form: in memory, on IPC, in the phone remote and in every other file the ids
   are still numbers.
2. `crates/oxitide-core/src/refs.rs` has the typed refs and
   `ArtistLink { ref, name }` (`refs.rs:409`); `ui/src/lib/refs.ts` and
   `ui/src/lib/artwork.ts` already know the string form (T5). No call site uses
   them yet.

---

## A. Rust types that carry ids

### A.1 `crates/oxitide-audio` (the engine and the queue)

| Type (file:line) | Field | Rust type | serde | Where it goes | Class |
|---|---|---|---|---|---|
| `QueueItem` (`audio/src/queue.rs:8`) | `track_id` (`:9`) | `u64` | plain field, no rename | IPC `state`/`now_playing`/`get_playback_state`/`get_queue_page`; session + history mirrors; perf; phone | SHARED |
| `QueueItem` | `cover` (`:18`) | `Option<String>` | `#[serde(default)]`, always serialized | same as above; also persisted | SHARED (`ArtRef`) |
| `QueueItem` | `artist_refs` (`:23`) | `Vec<ArtistRef>` | `default`, `skip_serializing_if = "Vec::is_empty"` | same; persisted through `stored_ref` | SHARED (`Vec<ArtistLink>`) |
| `QueueItem` | `album_id` (`:25`) | `Option<u64>` | `default`, `skip_serializing_if = "Option::is_none"` | same; persisted | SHARED (`Option<AlbumRef>`) |
| `ArtistRef` (`queue.rs:36`) | `id` (`:37`) | `u64` | plain `id` | queue IPC + `stored_ref` (`{ref,name}` on disk) | SHARED — becomes core's `ArtistLink { ref, name }` |
| `ArtistRef` | `name` (`:38`) | `String` | plain | as above | SHARED |
| `PlaybackState` (`audio/src/engine.rs:50`) | `current` (`:55`) | `Option<QueueItem>` | plain | IPC `state` | SHARED |
| `PlaybackState` | `queue` (`:86`) | `Arc<Vec<QueueItem>>` | `#[serde(skip)]` (the DTO adds it) | in-process; desktop DTO copies it | SHARED |
| `PlaybackState` | `queue_rev` (`:88`) | `u64` | plain | IPC | not an id (revision) |
| `EngineEvent` (`engine.rs:109`) | `State(PlaybackState)` / `NowPlaying(Option<QueueItem>)` | — | — | in-process, mapped to `EngineEventDto` | SHARED |
| `EngineCmd` (`engine.rs:129`) | `items: Vec<QueueItem>` in `PlayTracks`, `PlayShuffled`, `RestoreSession`, `Enqueue`, `EnqueueNext`, `EnqueueAt` (`:131-175`) | — | — | in-process only | SHARED |
| `StreamResolver` (`engine.rs:29`) | `resolve(&self, track_id: u64, quality)` | `u64` | — | in-process trait; `TidalResolver` implements it | SHARED — becomes `&TrackRef` |
| `Inner.position_track` (`engine.rs:289`, init `:510`) | — | `AtomicU64` | — | in-process hot path; **`0` is the sentinel** (`.unwrap_or(0)` at `:845`) | SHARED — cannot hold a ref as `AtomicU64` |
| `PendingSeek` (`engine.rs:2546`) | `track_id` (`:2548`) | `u64` | — | in-process; `#[derive(Copy)]` | SHARED |
| `SessionOutcome::OutputError` (`engine.rs:2556`) | `track_id` (`:2558`) | `u64` | — | in-process error path | SHARED |
| `PendingPlan` (`engine.rs:2271`) | `head_track` (`:2275`) | `Option<u64>` | — | in-process (AutoMix) | SHARED |
| internal helpers (`engine.rs`) | `restart_at_position(…, track_id: u64)` `:2106`; `cached_beat(…, track_id: u64)` `:2223`; `upcoming_track() -> Option<u64>` `:2291`; `TrackStream.item: QueueItem` `:1088`; `cache_key: Arc<Mutex<Option<CacheKey>>>` `:1093` | `u64` | — | in-process | SHARED |
| `CacheKey` (`audio/src/cache.rs:19`) | `track_id` (`:20`) | `u64` | not serialized; `Copy, Hash` | in-memory key + **file name** | SHARED |
| `CacheKey::file_name` (`cache.rs:27`) | — | `String` | — | `{track_id}-{quality}-{hash:016x}.fmp4`; disk | SHARED — V2-D24: `tidal:<n>` must keep the 1.x name |
| `DiskCache::find_offline` (`cache.rs:106`) | `track_id` (`:108`) | `u64` | — | scans names by prefix (`:114`) | SHARED |
| `CacheWriter.meta` (`cache.rs:409`) | — | `Option<Vec<u8>>` | — | `.fmp4.meta` sidecar; the bytes are a `StreamPlan` with no id (`cache.rs:378-386`) | name carries the id |
| `BeatClock` (`audio/src/beat.rs:39`) | `track_id` (`:40`) | `u64` | — | `EngineEvent::Beat` → desktop `beat` event + beat cache | SHARED |
| `Window` (`beat.rs:53`) | `track_id` (`:54`) | `u64` | — | in-process analysis window | SHARED |
| `TapState` (`beat.rs:71`) | `track_id` (`:72`) | `Option<u64>` | — | in-process tap state | SHARED |
| `BeatTap` (`beat.rs:182`) | `wants_ahead(track_id: u64, …)` `:233`; `push_ahead(track_id: u64, …)` `:255` | `u64` | — | in-process | SHARED |
| `AudioPerfEvent` (`audio/src/perf.rs:8`) | `track_id` in all nine variants (`:10-28`) | `u64` | — | perf hook → JSONL | SHARED (machine record) |

Adjacent types with **no** id, checked so they are not mistaken for carriers:
`StreamMeta` (`engine.rs:34`), `TransitionReport` (`automix.rs:625`),
`StreamInfo`/`ProbedFormat` (`decode.rs:26`, `:136` — symphonia's numeric
`track_id` is a container stream number, not ours), `AudioOutputSpec`
(`output.rs:74`).

### A.2 `crates/oxitide-app` (shell, persistence, integrations)

| Type (file:line) | Field | Rust type | serde | Where it goes | Class |
|---|---|---|---|---|---|
| `Session` (`app/src/session.rs:95`) | `queue` (`:97`) | `Vec<SessionItem>` | `#[serde(default)]` on the struct | `session.json` (+ `.parked`, `.bak`) | SHARED |
| `Session` | `play_source` (`:104`) | `Option<String>` | plain `Option<String>` (no `stored_ref`) | `session.json`; `RestoredSessionDto`; IPC | SHARED (V2-D34: `PlaylistRef`) |
| `Session` | `play_from` (`:106`) | `Option<PlayFrom>` | `skip_serializing_if = "Option::is_none"` | `session.json`; IPC | SHARED |
| `Session` | `owner` (`:115`) | `Option<u64>` | default/skip | `session.parked.json` | not a media id (TIDAL user id) |
| `SessionItem` (`session.rs:18`) | `track_id` (`:19-20`) | `u64` | `#[serde(with = "crate::stored_ref::id")]` | `session.json` only (the IPC gets `QueueItem`) | SHARED |
| `SessionItem` | `cover` (`:25`) | `Option<String>` | plain | `session.json` — **still a bare UUID or http URL** | SHARED |
| `SessionItem` | `artist_refs` (`:31-35`) | `Vec<ArtistRef>` | `with = "stored_ref::artist_refs"`, skip empty | `session.json` | SHARED |
| `SessionItem` | `album_id` (`:36-40`) | `Option<u64>` | `with = "stored_ref::opt_id"`, skip none | `session.json` | SHARED |
| `PlayFrom` (`session.rs:86`) | `route` (`:89`) | `Option<serde_json::Value>` | plain | `session.json`; it embeds a UI `Route` whose `id` is a number for album/artist/radio (`ui/src/lib/nav.svelte.ts:58-64`) | MIXED — the field is UI state, but its id is a shared-surface route |
| `PlayFrom` | `track_ids` (`:90`) | `Vec<u64>` | plain | `session.json`; **written as bare numbers** (V2-D34 prose covers this) | SHARED |
| `HistoryRecord` (`app/src/history.rs:30`) | `track_id` (`:31`) | `u64` | plain (IPC); file uses `StoredRecord` | History page, stats, `historyToQueueItem`, IPC | SHARED |
| `HistoryRecord` | `cover` (`:37`) | `Option<String>` | `default` | IPC; file | SHARED |
| `HistoryRecord` | `artist_refs` (`:44-45`) | `Vec<ArtistRef>` | default/skip | IPC; file | SHARED |
| `HistoryRecord` | `album_id` (`:46-47`) | `Option<u64>` | default/skip | IPC; file | SHARED |
| `StoredRecord` (`history.rs:58`) | `track_id` (`:60-62`) | `u64` | `with = "stored_ref::id"` | `history.jsonl` | SHARED/disk |
| `StoredRecord` | `cover` (`:67-68`) | `Option<String>` | plain | `history.jsonl` (bare UUID/URL) | SHARED/disk |
| `StoredRecord` | `artist_refs` (`:72-77`) | `Vec<ArtistRef>` | `with = "stored_ref::artist_refs"` | `history.jsonl` | SHARED/disk |
| `StoredRecord` | `album_id` (`:78-83`) | `Option<u64>` | `with = "stored_ref::opt_id"` | `history.jsonl` | SHARED/disk |
| `TopEntry` (`history.rs:593`) | `track_id` (`:599`), `cover` (`:600`) | `u64`, `Option<String>` | plain | `get_stats` IPC | SHARED |
| `TopTrack` (`history.rs:604`) | `track_id` (`:605`), `cover` (`:609`) | `u64`, `Option<String>` | plain | `get_stats` IPC | SHARED |
| `Tally` (`history.rs:724`) | `track_id` (`:728`), `cover` (`:729`) | `u64`, `Option<String>` | — | in-memory stats accumulator | in-process |
| `HistoryStore.records` (`history.rs:323`) / `compute_stats` (`history.rs:627`, `:636`) | `records: VecDeque<HistoryRecord>`; `tracks: HashMap<u64, (TopTrack, i64)>` | `u64` keys | — | memory | in-process |
| `TrackFlagEntry` (`app/src/track_flags.rs:27`) | *(no id field)* | — | `explicit`/`ai`/`fetched_at` only | value of the maps below | — |
| `TrackFlagsStore.memory` (`track_flags.rs:136`) | — | `HashMap<u64, TrackFlagEntry>` | — | memory | SHARED key (TIDAL-only data) |
| `track_flags::DiskCache` (`track_flags.rs:126`) | `tracks` (`:130`) | `HashMap<String, TrackFlagEntry>` | JSON object | `cache/track_flags.json`; key written `id.to_string()` (`:287`), read `key.parse::<u64>()` (`:168`) | SHARED key / TIDAL data |
| `track_flags::remap_start` (`track_flags.rs:63`) | `ids`/`kept` | `&[u64]` | — | in-process (content filters) | SHARED |
| `LyricsDto` (`app/src/lyrics.rs:21`) | `track_id` (`:22`) | `u64` | plain | `get_lyrics` IPC; also persisted inside the cache entries | SHARED field / TIDAL lookup |
| `LyricsRequest` (`lyrics.rs:30`) | `track_id` (`:31`) | `u64` | — | in-process | SHARED field |
| `lyrics::DiskCache` (`lyrics.rs:45`) | `tracks` (`:46`) | `HashMap<u64, CacheEntry>` | JSON object (numeric keys become `"123"`) | `cache/lyrics.json` | SHARED key |
| `LyricsService.memory` (`lyrics.rs:71`) | — | `HashMap<u64, CacheEntry>` | — | memory | SHARED key |
| `AlbumDateEntry` (`app/src/album_dates.rs:26`) | *(no id field)* | — | date + fetched_at | map value | — |
| `album_dates::DiskCache` (`album_dates.rs:39`) | `albums` (`:43`) | `HashMap<String, AlbumDateEntry>` | JSON object | `cache/album_dates.json`; key `id.to_string()` (`:165`), read `parse::<u64>()` (`:79`) | TIDAL-only data, numeric key |
| `AlbumDatesStore.memory` (`album_dates.rs:47`) | — | `HashMap<u64, AlbumDateEntry>` | — | memory | TIDAL key |
| `artwork::DiskCache` (`app/src/artwork.rs:26`) | `palettes` (`:29`) | `HashMap<String, PaletteDto>` | JSON object, `version` 6 | `cache/palettes.json` | key `"{room}\|{uuid}"` (`:134`) — art id inside a string key |
| `PaletteDto` (`artwork.rs:40`) | *(no id)* | — | — | IPC `analyze_cover` | — |
| `ArtworkService.memory` (`artwork.rs:84`) | — | `HashMap<String, PaletteDto>` | — | memory | art key |
| `TrackMeta` (`app/src/media_controls.rs:32`) | `track_id` (`:33`), `cover` (`:38`) | `u64`, `Option<String>` | — | SMTC / MPRIS; `cover_url` (`:71`), `track_path` (`:308`) | SHARED |
| `SessionUpdate` (`media_controls.rs:41`) | `Track(Option<TrackMeta>)` | — | — | in-process channel | SHARED |
| `presence::Sent` (`app/src/discord/presence.rs:29`) | `track_id` (`:30`) | `Option<u64>` | — | Discord dedupe state | SHARED |
| `presence::track_url` (`presence.rs:71`) | `track_id` | `u64` | — | **external**: `https://tidal.com/track/{id}` used as the Discord button (`:135`) | SHARED field / TIDAL URL |
| `Autoplay` (`app/src/autoplay.rs:32`) / `Run` (`:39`) | `picked: HashSet<u64>` (`:44`), `attempted: Option<(u64,u64)>` (`:47`) | `u64` | — | memory | SHARED |
| `RemoteTrack` (`app/src/remote/events.rs:28`) | `track_id` (`:29`), `cover` (`:33`) | `u64`, `Option<String>` | `#[serde(rename_all = "camelCase")]` → `trackId`, `cover` | phone SSE `state` | SHARED |
| `RemoteState` (`events.rs:52`) | `current: Option<RemoteTrack>` (`:56`) | — | camelCase | phone SSE `state`, `get_remote_state` | SHARED |
| `FavoriteChange` (`events.rs:218`) | `id` (`:220`) | `u64` | plain | desktop `favorite_changed` + SSE `favorite` | SHARED |
| `QueuePage` (`events.rs:245`) | `items: Vec<QueueItem>` (`:246`) | — | camelCase | phone `get_queue_page` | SHARED |
| `RemoteCommand` (`app/src/remote/rpc.rs:91`) | id-carrying variants `:111-240` (`PlayTrackIds.ids`, `PlayPageItems.items`, `QueueAdd/PlayNext.items`, `GetMix.id`, `GetTrackRadio/GetArtistRadio/GetSimilarArtists`, `GetAlbum*`, `GetPlaylist*`, `GetArtist*`, `GetTrack`, `GetLyrics.track_id`, `AnalyzeCover.uuid`, `GetFavoriteIds`, `GetUserPlaylists`, `GetCollectionItems.folder_id`, `GetHistoryPage`, `SetFavorite*`, `AddPlaylistTracks.id/track_ids`) | `u64`/`String`/`QueueItem` | — | RPC parse/execute | MIXED (same split as the commands) |
| `PageTrackDto` (`app/src/commands.rs:1580`) | `id` (`:1581`), `cover` (`:1591`) | `u64`, `Option<String>` | `#[serde(default)]` fields | `play_page_items` IPC + phone RPC; `embedded()` (`:1599-1617`) | TIDAL-ONLY input, SHARED output |
| `RemovedPlaylistRow` (`commands.rs:1500`) | `track_id` (`:1502`) | `u64` | `Deserialize` | `restore_playlist_items` IPC | TIDAL-ONLY |
| `TrackFlagDto` (`commands.rs:2317`) | `track_id` (`:2318`) | `u64` | plain | `get_track_flags` IPC | SHARED field / TIDAL data |
| `PlayCountDto` (`commands.rs:2325`) | `track_id` (`:2326`) | `u64` | plain | `get_play_counts` IPC | SHARED field |
| `AlbumDateDto` (`commands.rs:2332`) | `album_id` (`:2333`) | `u64` | plain | `get_album_release_dates` IPC | TIDAL-ONLY |
| `RestoredSessionDto` (`commands.rs:2340`) | `queue` (`:2341`), `play_source` (`:2346`), `play_from` (`:2348`) | — | plain | `get_restored_session` IPC | SHARED |
| `HistoryPageDto` (`commands.rs:1934`) | `items: Vec<HistoryRecord>` (`:1935`) | — | plain | `get_history_page` IPC | SHARED |
| `PageTrackDto::embedded()` (`commands.rs:1599`) | `QueueItem { track_id: self.id, … }` (`:1606-1616`) | `u64` | — | **boundary**: TIDAL page id → queue ref | MIXED |
| `queue_item_from_track` (`commands.rs:1654`) | `track_id: track.id` (`:1656`), `artist_refs` (`:1671-1678`), `album_id` (`:1679`) | `u64` | — | **the main boundary**: TIDAL `Track` → `QueueItem` | MIXED |
| `queue_items_from_page_items` (`commands.rs:1687`) | `HashMap<u64, QueueItem>` (`:1699`) | `u64` key | — | in-process dedupe/resolve | in-process |
| `filter_playable_items` / `resolve_playable_items` (`commands.rs:1725-1772`) | `ids: &[u64]`, `HashMap<u64, TrackFlagEntry>` (`:1748`) | `u64` | — | in-process | in-process |
| `apply_content_filters` (`commands.rs:2177`) | `ids: Vec<u64>` (`:2202`) read from **the shared queue** | `u64` | — | command → TIDAL flags → queue prune | MIXED (shared queue → TIDAL ids inside Rust) |
| `SessionSaver`/`session_from_state` (`session.rs:280`, `:333-364`) | `store.get(item.track_id)` (`:347`) | `u64` | — | shared queue → TIDAL flag cache | MIXED |
| `AppState::favorite_changed` (`app/src/state.rs:315`) | `id: u64` | `u64` | — | desktop event + phone SSE | SHARED |
| `commands.rs` event fan-out | `last_track: Mutex<Option<u64>>` (`:517`), `tooltip_track: Mutex<Option<Option<u64>>>` (`:521`), `set_tooltip` (`:522-530`) | `u64` | — | dedupe for SMTC/Discord/tray | SHARED |
| `app/src/perf.rs` | `"track_id": track_id` in every `audio` row (`:197-207`) | `u64` | JSON | perf `<run>.jsonl` | SHARED (machine record) |

### A.3 `crates/oxitide-tidal` DTOs that cross IPC

These are TIDAL-only by V2-D20/V2-D26: they keep numeric ids and are the
"boundary" side from which a ref is built.

| Type (file:line) | id fields | serde | Where it goes |
|---|---|---|---|
| `models::ArtistRef` (`tidal/src/models.rs:4`) | `id: u64` (`:5`) | plain | every TIDAL DTO (`Track.artists`, `Album.artists`, `PageItem.artist_refs`, `FeedActivity.artists`) |
| `models::AlbumRef` (`models.rs:10`) | `id: u64` (`:11`), `cover: Option<String>` (`:14`) | `releaseDate` rename | `Track.album` |
| `models::Track` (`models.rs:32`) | `id` (`:33`), `artists` (`:38`), `album` (`:40`) | `audioQuality`, `trackNumber`, `volumeNumber`, `dateAdded` renames | catalog/search/radio/playlist/favorites IPC |
| `models::Album` (`models.rs:70`) | `id` (`:71`), `artists` (`:74`), `cover` (`:76`) | `numberOfTracks`, `releaseDate`, `audioQuality`, `type`, `dateAdded` | catalog/favorites IPC |
| `models::Artist` (`models.rs:137`) | `id` (`:138`), `picture` (`:141`), `cover_fallback` (`:150`), `user_id` (`:162`) | mixed renames/aliases | catalog/favorites/profiles IPC |
| `models::Playlist` (`models.rs:254`) | `uuid` (`:255`), `image` (`:264`), `square_image` (`:268`), `creator.id` (`:228`) | camelCase renames; `creator` skipped on serialize | sidebar/playlist IPC |
| `models::CreditContributor` (`models.rs:130`) | `artist_id` (`:133`) | `camelCase` → `artistId` | `get_track_credits` IPC |
| `models::BioSegment` (`models.rs:185`) | `artist_id` (`:188`) | `camelCase` → `artistId` | `get_artist_profile` IPC |
| `models::Mix` (`models.rs:406`) | `id: String` (`:408`), `image` (`:416`) | plain | mixes IPC |
| `models::SearchResults`/`TopHit` (`models.rs:338`, `:372`) | embeds the above | tagged enum | `search`/`search_type` |
| `pages::PageItem` (`tidal/src/pages.rs:8`) | `id: String` (`:10`), `artwork` (`:19`), `artist_refs` (`:42`) | `item_type` verbatim | `get_home`/`get_explore`/`get_page`/`get_for_you`/`get_artist_page`/`get_purchases` |
| `pages::MixDetail` (`pages.rs:99`) | `id` (`:100`), `artwork` (`:104`), `tracks` | plain | `get_mix` |
| `feed::FeedActivity` (`tidal/src/feed.rs:12`) | `id: u64` (album) (`:14`), `artwork` (`:19`), `artists` (`:31`) | `camelCase` | `get_feed` |
| `later::LaterIds` (`tidal/src/later.rs:85`) | `tracks/albums/artists: Vec<u64>`, `playlists/mixes: Vec<String>` (`:86-90`) | plain | `get_save_for_later_ids` |
| `later::LaterRef` (`later.rs:71`), `LaterItem` (`:97`), `LaterEntry` (`:106`) | `id: String` / the models above | tagged `kind`/`item` | `get_save_for_later_page` |
| `library::FavoriteIds` (`tidal/src/library.rs:38`) | three `Vec<u64>` (`:39-41`) | plain | `get_favorite_ids` |
| `folders::CollectionFolder` (`tidal/src/folders.rs:20`) | `id: String` (`:21`) | `totalNumberOfItems` | `get_collection_items`, `create_folder` |
| `shares::PlaylistMember` (`tidal/src/shares.rs:19`) | `id: u64` (user) (`:20`), `picture` (`:23`) | plain | `playlist_members` |
| `profiles::EditableProfile` (`tidal/src/profiles.rs:85`) | `artist_id` (`:86`), banner/logo `ArtFile.href` | `camelCase` | `get_editable_profile`/`update_my_profile` |
| `profiles::UserProfile` (`profiles.rs:338`) | `user_id` (`:339`), `artist_id` (`:347`), `picture` (`:344`) | `camelCase` | `get_my_profile` |
| `profiles::ArtistArt`/`ArtFile` (`profiles.rs:67`, `:56`) | `href: String` | `camelCase` | profile editor previews |

Name collisions to fix in T9/T10, not just convert: `oxitide_tidal::models::ArtistRef`
(`{id,name}`) and `oxitide_audio::queue::ArtistRef` (`{id,name}` today) are
different types with the same name; after T9 the second becomes
`ArtistLink {ref,name}` while the first stays `{id,name}`. The same happens in
`ui/src/lib/api.ts`, where one `ArtistRef` interface (`api.ts:7`) serves both
`Track.artists` and `QueueItem.artist_refs`.

---

## B. Tauri commands

186 `#[tauri::command]` declarations in `crates/oxitide-app/src/commands.rs`
(`Select-String -Path crates\oxitide-app\src\commands.rs -Pattern '^#\[tauri::command'`
= 186) and 186 entries in `generate_handler!` (`main.rs:386-573`; a name-by-name
diff found no command missing from either side and no handler entry without a
command). **77 carry a media id; 109 do not.** The 109 are listed only as a
count per the task; they are the auth/session, scrobble, player-transport,
queue-index, device/output, DSP, appearance, window, remote-pairing, updater,
log and diagnostics commands (queue and playlist *indices* are not ids).

Every row below is in `commands.rs` unless the file says otherwise.

| Command (line) | id in | id out | Class | Reason |
|---|---|---|---|---|
| `get_home` (641) | — | `PageSection[]` → `PageItem.id`, `artwork`, `artist_refs[].id` | TIDAL-ONLY | V2-D20: Home rows keep numeric ids |
| `get_explore` (649) | — | same | TIDAL-ONLY | Explore |
| `get_page` (659) | — | same | TIDAL-ONLY | TIDAL page |
| `get_feed` (673) | — | `FeedActivity.id` (album), `artists[].id`, `artwork` | TIDAL-ONLY | TIDAL feed |
| `get_lyrics` (682) | `track_id: u64` | `LyricsDto.track_id` | **MIXED** | player panel is shared, the lookup and its cache key are TIDAL (`lyrics.rs:101-125`); V2-D34 keeps `tidal:<n>` cache keys |
| `get_favorite_mixes` (781) | — | `Mix.id` | TIDAL-ONLY | V2-D26 keeps TIDAL DTOs |
| `get_mix` (789) | `id: String` | `MixDetail.id`, `tracks[].id`, `artwork` | TIDAL-ONLY | mix is not a ref kind |
| `get_for_you` (797) | — | `PageSection[]` | TIDAL-ONLY | TIDAL page |
| `get_track_radio` (805) | `track_id: u64` | `Track[]` | TIDAL-ONLY | TIDAL station |
| `get_artist_radio` (816) | `artist_id: u64` | `Track[]` | TIDAL-ONLY | TIDAL station |
| `get_similar_artists` (827) | `artist_id: u64` | `Artist[]` | TIDAL-ONLY | V2-D20 |
| `get_collection_items` (838) | `folder_id: Option<String>` | `CollectionEntry` (folder `id`, playlist `uuid`) | TIDAL-ONLY | TIDAL collection folders |
| `create_folder` (851) | `parent_id` | `CollectionFolder.id` | TIDAL-ONLY | TIDAL folders |
| `rename_folder` (864) | `id: String` | — | TIDAL-ONLY | TIDAL folders |
| `remove_collection_entry` (876) | `kind`, `id: String` | — | TIDAL-ONLY | TIDAL collection |
| `move_playlists_to_folder` (888) | `ids: Vec<String>`, `folder_id` | — | TIDAL-ONLY | TIDAL collection |
| `get_purchases` (900) | — | `PageItem[]` | TIDAL-ONLY | TIDAL page |
| `get_album` (909) | `id: u64` | `Album` (`id`, `artists`, `cover`) | TIDAL-ONLY | V2-D20 |
| `get_album_tracks` (917) | `id: u64` | `Track[]` | TIDAL-ONLY | V2-D20 |
| `get_album_info` (925) | `id: u64` | `AlbumInfo` (no id) | TIDAL-ONLY | V2-D20 |
| `get_track` (933) | `id: u64` | `Track` | TIDAL-ONLY | V2-D20 |
| `get_track_credits` (941) | `id: u64` | `TrackCredits…artistId` | TIDAL-ONLY | V2-D20 |
| `get_playlist` (952) | `id: String` | `Playlist.uuid` | TIDAL-ONLY | TIDAL playlists stay TIDAL (V2-D21) |
| `get_playlist_tracks` (960) | `id: String` | `Track[]` | TIDAL-ONLY | as above |
| `get_artist` (971) | `id: u64` | `Artist` | TIDAL-ONLY | V2-D20 |
| `get_artist_profile` (997) | `id: u64` | `ArtistProfile.bioSegments[].artistId` | TIDAL-ONLY | V2-D20 |
| `get_artist_top_tracks` (1008) | `artist_id` | `Track[]` | TIDAL-ONLY | V2-D20 |
| `get_artist_albums` (1020) | `artist_id` | `Album[]` | TIDAL-ONLY | V2-D20 |
| `get_artist_top_tracks_page` (1034) | `artist_id` | `TrackPageDto` (`Track[]`) | TIDAL-ONLY | V2-D20 |
| `get_artist_albums_all` (1053) | `artist_id` | `Album[]` | TIDAL-ONLY | V2-D20 |
| `get_artist_page` (1065) | `artist_id` | `PageSection[]` | TIDAL-ONLY | V2-D20 |
| `search` (1076) | — | `SearchResults` | TIDAL-ONLY | V2-D26 keeps TIDAL search; generic `search_source` is new |
| `search_type` (1087) | — | `SearchResults` | TIDAL-ONLY | as above |
| `get_favorite_tracks` (1106) | — | `Track[]` | TIDAL-ONLY | TIDAL favorites |
| `get_favorite_albums` (1114) | — | `Album[]` | TIDAL-ONLY | TIDAL favorites |
| `get_favorite_artists` (1122) | — | `Artist[]` | TIDAL-ONLY | TIDAL favorites |
| `get_my_profile` (1131) | — | `UserProfile.userId/artistId/picture` | TIDAL-ONLY | TIDAL profile |
| `get_user_public_playlists` (1140) | `user_id: u64` | `Playlist[]` | TIDAL-ONLY | TIDAL profile |
| `get_editable_profile` (1171) | — | `EditableProfile.artistId` | TIDAL-ONLY | TIDAL profile |
| `update_my_profile` (1184) | — | `EditableProfile.artistId` | TIDAL-ONLY | TIDAL profile |
| `set_favorite_track` (1270) | `track_id: u64` | — (emits `favorite_changed`) | TIDAL-ONLY (shared state) | V2-D26 keeps TIDAL commands; the shared favorite state must be ref-keyed and this writer takes `tidalId(ref)` until the generic `set_favorite(ref,on)` exists |
| `set_favorite_album` (1284) | `album_id: u64` | — | TIDAL-ONLY (shared state) | as above |
| `set_favorite_artist` (1298) | `artist_id: u64` | — | TIDAL-ONLY (shared state) | as above |
| `get_favorite_ids` (1312) | — | `FavoriteIds` (three `Vec<u64>`) | TIDAL-ONLY (shared state) | feeds the shared favorites store; T10 converts at the store |
| `get_save_for_later_ids` (1321) | — | `LaterIds` | TIDAL-ONLY | TIDAL Save for Later |
| `get_save_for_later_page` (1338) | — | `LaterEntry` (Track/Album/Artist/Playlist/Mix) | TIDAL-ONLY | as above |
| `set_save_for_later` (1366) | `kind`, `id: String` | — | TIDAL-ONLY | as above |
| `playlist_invite` (1391) | `uuid: String` | `PlaylistInvite` (no media id) | TIDAL-ONLY | TIDAL shares |
| `playlist_members` (1417) | `uuid: String` | `PlaylistMember.id` (user), `picture` | TIDAL-ONLY | TIDAL shares |
| `create_playlist` (1428) | — | `Playlist.uuid` | TIDAL-ONLY | TIDAL playlists |
| `set_playlist_public` (1440) | `id: String` | — | TIDAL-ONLY | TIDAL playlists |
| `rename_playlist` (1452) | `id: String` | — | TIDAL-ONLY | TIDAL playlists |
| `delete_playlist` (1465) | `id: String` | — | TIDAL-ONLY | TIDAL playlists |
| `add_playlist_tracks` (1474) | `id: String`, `track_ids: Vec<u64>` | `Vec<u64>` | TIDAL-ONLY | TIDAL playlist write; non-TIDAL refs cannot be added (V2-D21) |
| `remove_playlist_items` (1487) | `id: String` | — | TIDAL-ONLY | TIDAL playlist |
| `restore_playlist_items` (1507) | `id`, `rows[].track_id` | — | TIDAL-ONLY | TIDAL playlist undo |
| `move_playlist_items` (1520) | `id: String` | — | TIDAL-ONLY | TIDAL playlist |
| `get_user_playlists` (1533) | — | `Playlist[]` | TIDAL-ONLY | TIDAL playlists |
| `get_favorite_tracks_page` (1541) | — | `TrackPageDto` | TIDAL-ONLY | TIDAL favorites |
| `get_playlist_tracks_page` (1558) | `id: String` | `TrackPageDto` | TIDAL-ONLY | TIDAL playlists |
| `play_track_ids` (1777) | `ids: Vec<u64>`, `start` | queue of `QueueItem` (ids) | **MIXED** | input is a TIDAL id list resolved through TIDAL; the output queue is shared — this is the boundary that must build `TrackRef`s |
| `play_page_items` (1810) | `items: Vec<PageTrackDto>` (`id: u64`) | queue of `QueueItem` | **MIXED** | TIDAL page feed in, shared queue out |
| `play_tracks` (1847) | `items: Vec<QueueItem>` | queue | SHARED | V2-D20/D26: queue commands keep `QueueItem` |
| `get_history_page` (1942) | — | `HistoryPageDto` → `HistoryRecord` ids | SHARED | V2-D20 history |
| `get_stats` (1961) | — | `Stats` → `TopEntry.track_id`, `TopTrack.track_id`, `cover` | SHARED | history stats |
| `get_play_counts` (2010) | `ids: Vec<u64>` | `PlayCountDto.track_id` | **MIXED** | data is local history keyed by the shared id; the command is called from TIDAL track tables today (`sortData.svelte.ts:34`) and from History tomorrow |
| `get_album_release_dates` (2030) | `ids: Vec<u64>` | `AlbumDateDto.album_id` | TIDAL-ONLY | TIDAL OpenAPI; local albums have no such date |
| `get_track_flags` (2052) | `ids: Vec<u64>` | `TrackFlagDto.track_id` | **MIXED** | TIDAL-only API and cache, but History (shared) calls it (`History.svelte:87-95`) |
| `queue_add` (2277) | `items: Vec<QueueItem>` | — | SHARED | V2-D26 |
| `queue_play_next` (2287) | `items: Vec<QueueItem>` | — | SHARED | V2-D26 |
| `queue_insert` (2297) | `items: Vec<QueueItem>` | — | SHARED | V2-D26 |
| `get_playback_state` (2310) | — | `StateDto` → `QueueItem` (ids) | SHARED | queue/player |
| `get_restored_session` (2355) | — | `RestoredSessionDto` (queue, `play_source`, `play_from.track_ids`) | SHARED | session |
| `restore_session` (2384) | `items: Vec<QueueItem>` | — | SHARED | session |
| `set_play_source` (2406) | `id: Option<String>` (playlist), `from.track_ids` | — | SHARED | session's play source (V2-D34) |
| `perf_queue_build` (2467) | `items: Vec<QueueItem>` | — | SHARED | perf builds the real queue type |
| `analyze_cover` (3381) | `uuid: String` | `PaletteDto` | **MIXED** | the current cover is a shared `ArtRef`; the service takes a bare TIDAL uuid/URL and the phone only lets a UUID through (`rpc.rs:345-354`) |

Note on the four "TIDAL-ONLY (shared state)" rows: the commands stay numeric per
V2-D26, but the **state** they feed (`favorites` on the desktop, the phone, and
`favorite_changed`) is a shared surface. T10 must keep that store ref-keyed and
convert only at these calls. V2-D26's generic `set_favorite(ref, on)` is the
long-term replacement and is not part of T9.

---

## C. Events the Rust side emits to the webview

| Event (emitter) | Payload type | id fields | Class |
|---|---|---|---|
| `playback_event` (`position_feed.rs:24`, emitted at `commands.rs:570`; UI listens `player.svelte.ts:126`) | `player::EngineEventDto` (`player.rs:124-146`) | see the variants below | SHARED |
| ├ `state` | `StateDto` (`player.rs:152-158`) = flattened `PlaybackState` + `Option<Arc<Vec<QueueItem>>>` | `current.track_id/cover/artist_refs/album_id`, `queue[].*` (only when `queue_rev` moved, `player.rs:173-185`) | SHARED |
| ├ `now_playing` | `{ item: Option<QueueItem> }` | the item's ids | SHARED |
| ├ `beat` | `{ track_id: u64, bpm, period_ms, anchor_ms, confidence }` (`player.rs:135-141`) | `track_id` | SHARED (local analysis) |
| ├ `position` / `error` | `position_ms`/`duration_ms`/`lead_ms`; `code`/`message` | none | — |
| `scrobble://scrobbled` (`main.rs:299-301`; UI `App.svelte:362`) | bare `u64` `track_id` | `track_id` | SHARED — the badge is keyed by the queue item's id (`scrobbled.svelte.ts`) |
| `favorite_changed` (`state.rs:318`, `remote/host.rs` constant; UI `App.svelte:296`) | `FavoriteChange { kind, id: u64, favorite }` (`remote/events.rs:218-222`) | `id` | SHARED |
| `playback_event` via the phone SSE `state` (`remote/events.rs:529`) | `RemoteState` (`events.rs:52-72`) | `current.trackId`, `current.cover` | SHARED |
| phone SSE `favorite` (`events.rs:539`) | `FavoriteChange` | `id` | SHARED |
| `output_devices_changed` (`commands.rs:2541`) | `()` | none | — |
| `auth://success` (`main.rs:143`) | `SessionInfoDto` | `user_id` (account, not media) | — |
| `remote_status`, `remote_pair_request`, `session_expired`, `titlebar://snap`, `level_frame`, `update_*`, `scrobble://status`, `scrobble://auth-error` | — | none | — |

The phone's SSE `state` is the only event path that deliberately omits the queue
(`RemoteState.queue_len`/`queue_rev`, `events.rs:52-68`); the queue itself ships
only through `get_queue_page`'s `QueuePage.items` (`events.rs:245-252`).

---

## D. Phone remote

### D.1 RPC methods (`crates/oxitide-app/src/remote/rpc.rs`)

The allowlist is `ALLOWLIST` (`rpc.rs:26-86`) and the typed seam is
`RemoteCommand` (`rpc.rs:91-241`). 33 of the 51 allowlisted methods carry an id
(the allowlist count is a `"name"` regex over the `ALLOWLIST` literal; the 33
are the rows below).

| Method (rpc.rs parse line) | id-carrying params / result | Class |
|---|---|---|
| `play_track_ids` (418) | `ids: Vec<u64>` in; queue out | MIXED (TIDAL in, shared queue out) |
| `play_page_items` (427) | `items[].id: u64`, `items[].cover` in; queue out | MIXED |
| `queue_add`, `queue_play_next` (443) | `items: Vec<QueueItem>` in; `cover` sanitised at `:447` | SHARED |
| `get_queue_page` (465) | `QueuePage.items: Vec<QueueItem>` out | SHARED |
| `get_remote_state` (475) | `RemoteState.current.trackId`, `.cover` out | SHARED |
| `get_mix` (483) | `id: String` (safe-id checked `:484`) | TIDAL-ONLY |
| `get_track_radio` (486), `get_artist_radio` (489), `get_similar_artists` (492) | `track_id` / `artist_id: u64` | TIDAL-ONLY |
| `get_album` (495), `get_album_tracks` (498), `get_album_info` (501) | `id: u64` | TIDAL-ONLY |
| `get_playlist` (504), `get_playlist_tracks_page` (507) | `id: String` (safe-id checked) | TIDAL-ONLY |
| `get_artist` (515), `get_artist_page` (518), `get_artist_top_tracks_page` (521), `get_artist_albums_all` (530) | `id`/`artist_id: u64` | TIDAL-ONLY |
| `get_track` (534) | `id: u64` | TIDAL-ONLY |
| `get_lyrics` (537) | `track_id: u64` | MIXED |
| `analyze_cover` (549) | `uuid: String`, must pass `is_cover_uuid` (`:345-354`, checked `:551`) | MIXED |
| `get_favorite_tracks_page` (556), `get_favorite_albums` (563), `get_favorite_artists` (564) | results carry ids | TIDAL-ONLY |
| `get_favorite_ids` (565) | three `Vec<u64>` out | TIDAL-ONLY |
| `get_user_playlists` (566) | `Playlist.uuid` out | TIDAL-ONLY |
| `get_collection_items` (567) | `folder_id: Option<String>` in; folder/playlist ids out | TIDAL-ONLY |
| `get_history_page` (575) | `HistoryRecord` ids out | SHARED |
| `set_favorite_track` (582), `set_favorite_album` (586), `set_favorite_artist` (590) | `track_id`/`album_id`/`artist_id: u64` | TIDAL-ONLY (shared state) |
| `add_playlist_tracks` (597) | `id: String`, `track_ids: Vec<u64>` (bounded `:602`) | TIDAL-ONLY |

### D.2 Wire types in `remote/`

| Type (file:line) | id fields | Class |
|---|---|---|
| `RemoteTrack` (`remote/events.rs:28-37`) | `track_id` → `trackId`, `cover` | SHARED |
| `RemoteState` (`events.rs:52-72`) | `current: Option<RemoteTrack>`; `queue_len`/`queue_rev` | SHARED |
| `QueuePage` (`events.rs:245-252`) | `items: Vec<QueueItem>` | SHARED |
| `FavoriteChange` (`events.rs:218-222`) | `id` | SHARED |
| `SseMessage` (`events.rs:447-451`) | `id: u64` is the SSE message sequence, not a media id | — |
| `RemoteStatusDto`, `RemoteDeviceDto`, `PairingDto` (`remote/host.rs:27`, `:59`, `:52`), `PairRequestDto` (`remote/pairing.rs:153`) | device/pairing ids only (`String`) | — |
| `RemoteCommand` (`rpc.rs:91-241`) | the variants listed in D.1 | MIXED |

### D.3 The TIDAL-only cover rule (where it is enforced)

Two layers enforce it; both must be revisited when a cover becomes an `ArtRef`:

1. **RPC boundary** — `rpc.rs:374-384 trusted_cover`: a phone-supplied cover is
   kept only if it is a dashed UUID (`is_cover_uuid`, `:345-354`) or starts with
   `https://resources.tidal.com/` or `https://images.tidal.com/`. Applied to
   `play_page_items` (`:433`) and to `queue_add`/`queue_play_next` (`:447`);
   `analyze_cover` accepts only the UUID (`:551`).
2. **PC-side fetch** — `app/src/artwork.rs:114-126 ArtworkService::url`: a value
   starting with `https://resources.tidal.com/images/` is used as-is (rejecting
   `..`), everything else is treated as a UUID and expanded into a
   `resources.tidal.com` URL. So even a cover that got past the RPC cannot make
   the PC fetch another host.

`media_controls.rs:71-82 cover_url` is a third, unguarded producer: any
non-`http` string is expanded into a TIDAL CDN URL (this feeds SMTC and
Discord's large image).

---

## E. Files on disk

"Writer" is the function that serializes; all paths are under
`%APPDATA%\OxiTide\config\` unless noted (`docs/agents/app-shell.md:14`).

| File | Writer | Current shape of the id | V2-D34 row |
|---|---|---|---|
| `session.json` (+ `session.parked.json`, `.bak`, `.json.tmp`) | `session::save` (`session.rs:178`), `SessionItem` (`:16-44`) | `queue[].track_id` = `"tidal:<n>"` (string, `stored_ref::id`); `album_id` = `"tidal:<n>"` or null; `artist_refs` = `[{"ref":"tidal:<n>","name":…}]`; **`cover` = bare UUID / absolute http(s) URL / null**; **`play_source` = bare playlist UUID (no prefix)**; **`play_from.track_ids` = bare numbers**; `owner` = TIDAL user id | yes, for `track_id`, `album_id`, `artist_refs[]`, `cover`, `play_source`; `play_from.track_ids` is covered by the prose under the table ("Not converted … read as `tidal:<n>`") |
| `history.jsonl` | `history::to_line` (`history.rs:123`), `StoredRecord` (`:57-84`) | per line: `version: 1`, `track_id` = `"tidal:<n>"`, `album_id` = `"tidal:<n>"`/null, `artist_refs` = `[{ref,name}]`, **`cover` = bare UUID / URL / null** | yes (`track_id`, `album_id`, `artist_refs[]`, `cover`) |
| `cache/track_flags.json` | `TrackFlagsStore::save` (`track_flags.rs:274-303`) | `{version:1, tracks: {"<n>": {explicit, ai, fetched_at}}}` — **map key is the bare decimal number as a string**, read by `key.parse::<u64>()` (`:168`) | yes ("`track_flags.json` map keys `<n>` → `tidal:<n>`") |
| `cache/lyrics.json` | `LyricsService::save_disk` (`lyrics.rs:229-249`), `DiskCache` (`:44-47`) | `{tracks: {"<n>": {fetched_at, lyrics: {track_id: <n>, …}}}}` — numeric map keys become JSON strings; `LyricsDto.track_id` also a number inside the value; **no version field** | yes ("lyrics cache map keys") |
| `cache/palettes.json` | `ArtworkService::save_disk` (`artwork.rs:183-201`), `DiskCache` (`:25-30`) | `{version:6, palettes: {"<room>\|<uuid>": {…}}}` — the key is **`dark\|`/`light\|` + the TIDAL image UUID** (`:134`) | **yes but stale**: the table says "keys: TIDAL image UUID"; since `CACHE_VERSION 6` (`artwork.rs:23`) keys are room-prefixed. A T9/T11 reader must handle both |
| `cache/album_dates.json` | `AlbumDatesStore::save` (`album_dates.rs:155-181`) | `{version:1, albums: {"<n>": {date, fetched_at}}}` — numeric album id as the map key | **NOT LISTED** — no row in V2-D34 |
| audio cache dir (default `%APPDATA%\OxiTide\config\cache`, `config.cache.dir` overrides) | `DiskCache` (`audio/src/cache.rs:43-499`) | `{track_id}-{quality}-{hash:016x}.fmp4`, `….part`; sidecar `….fmp4.meta` holds a serialized `StreamPlan` (no id itself, name derives from the entry) | yes ("disk-cache file names") |
| perf `<run_id>.jsonl` (`perf/` or configured dir, `perf.rs:83`) | `PerfSession::audio_event` (`app/src/perf.rs:182-207`) | each `audio` row has `"track_id": <n>` (number) | **NOT LISTED** (machine output; only `scripts/perf/check.test.mjs` reads `track_id`) |
| `config.toml` | `Config::save` | no media ids (checked: `grep -i 'track_id\|album_id\|artist_id' config.rs` = none) | — |
| `remote.json` | `pairing::DeviceStore` | device ids only | — |
| `device_caps.json` | `device_caps.rs` | device ids only | — |
| UI `localStorage` `oxitide.nav` | `nav.svelte.ts:286-300` | route history; album/artist/radio routes hold **numbers** (`Route` at `nav.svelte.ts:58-64`) | **NOT LISTED** (UI-owned) |
| UI `localStorage` `oxitide.track-sorts` | `sortMemory.svelte.ts:61` | page keys `album:<n>`, `artist:<n>`, `playlist:<uuid>` (`Album.svelte:53`, `Artist.svelte:226`, `Playlist.svelte:95`, `ArtistAll.svelte:93`) | **NOT LISTED** |
| UI `localStorage` `oxitide.playlist-recency` | `playlistRecency.svelte.ts:39` | playlist UUID keys | **NOT LISTED** |

Two persisted shapes therefore fall outside V2-D34: `cache/album_dates.json`
(numeric album-id map keys, versioned file) and the perf JSONL's `track_id`.
The palettes row exists but no longer matches the code (room prefix). The UI's
localStorage shapes are not in the table at all because V2-D34 only speaks about
1.x app files; they still have to be handled because T10 changes `Route`.

---

## F. UI (`ui/src`)

`api.ts` is the contract; every other file is a consumer. Files that define or
read a queue/player/history/flag id, key a map/set by it, build a route from it,
or turn a TIDAL id into a queue item:

### F.1 `lib/` — types, stores and pure logic

| File | Lines | What it does with the id |
|---|---|---|
| `lib/api.ts` | 7, 8-12, 13-23, 24-30, 31-39, 50-60, 111-120, 121-138, 141-154, 173-181, 183-189, 204, 207-211, 222, 223-231, 234-240, 276-285, 286-294, 297-306, 307-341, 342-360, 645, 650-659, 666-694, 718-724, 739-750, 752-763 | DTO interfaces; **two boundary functions**: `trackToQueueItem` (`739`) and `historyToQueueItem` (`752`); `PageTrackInput.id` (`287`); `PlayFromDto.track_ids` (`359`); `RemoteTrack.trackId` (`651`) |
| `lib/player.svelte.ts` | 10-11, 28-29, 55-57, 126, 179-190, 224-236 | holds `state.current`/`state.queue`; applies `queue` only when present; remove/undo re-inserts the item |
| `lib/playSource.svelte.ts` | 39-41, 73-87, 108, 118-121, 128-130, 133, 148-150 | `trackIds = Set<number>`; `fromFor(track_id)` decides the "From …" line; persists `track_ids` |
| `lib/queueLinks.ts` | 10-16, 20-32, 36-53, 57-62 | builds album/artist routes from `album_id`/`artist_refs` or resolves via `getTrack` |
| `lib/nameLinks.ts` | 6-15, 20-30 | `hereTargets(route)` compares numeric route ids; `menuArtists` dedupes by artist id |
| `lib/nav.svelte.ts` | 45-67, 91-135, 208-232, 286-300 | `Route` carries `album/artist/artist-all/radio: number`, `playlist/mix/folder: string`; `routeForPageItem` parses numeric ids out of `PageItem.id`; route history is persisted |
| `lib/artwork.ts` | 25-40 | `coverUrl` already accepts `tidal:`/`url:` refs and bare UUIDs; `local:` returns `""` |
| `lib/favorites.svelte.ts` | 11-21, 31-39, 45-55, 57-70, 85-140 | three `SvelteSet<number>` for tracks/albums/artists, string keys for `touched` |
| `lib/later.svelte.ts` | 17-19, 26-36, 53-58, 76-120 | five `SvelteSet<string>` keyed by `String(id)` (playlists by UUID) |
| `lib/trackFlags.svelte.ts` | 13-16, 44-50, 56-57, 84-95, 97-130, 155-165 | `SvelteMap<number, TrackFlagInfo>` + `Set<number>` pending; batches `getTrackFlags(ids)` |
| `lib/lyrics.svelte.ts` | 11, 20-21, 32-34, 42, 51, 66 | holds `trackId` and aborts a fetch when `currentId !== track.track_id` |
| `lib/info.svelte.ts` | 7, 13, 24, 30, 33-34, 83-85 | `Map<number, Entry>` cache keyed by track id |
| `lib/scrobbled.svelte.ts` | 2-3, 8, 13 | one `trackId` badge |
| `lib/historyTime.ts` | 48-56 | dedupe key `` `${started_at}:${track_id}` `` |
| `lib/statsResolve.ts` | 8-9, 13, 17, 24, 41-54 | `Map<number, Promise<Artist>>`; resolves top-track ids via `getTrack` |
| `lib/homeSuggest.ts` | 7-31, 41-44, 76-85, 93-102, 117, 122, 129-134, 152-177 | `Map<number, Promise<Track>>` session cache, `Map<number, …>` by artist/album id, radio seeds `id: number` |
| `lib/sortData.svelte.ts` | 20-25, 34, 41, 57 | `SvelteMap<number, number>` plays and `SvelteMap<number, string\|null>` release dates; `Set<number>` attempted |
| `lib/media.ts` | 67-88 | `isPlayableTrack` requires a numeric `PageItem.id`; `pageTrackInput` casts `Number(item.id)` — **boundary** |
| `lib/radio.ts` | 53-75 | radio route `{name:"radio", id: trackId}`; artist radio route |
| `lib/viewData.ts` | 8-56 | cache keys `album:${id}`, `artist:${id}:…`, `radio:${trackId}`, `playlist:${id}`, `mix:${id}` |
| `lib/viewCache.ts` | 13-19, 117-122 | string keys; `invalidate("playlist:" + id)` prefix matching |
| `lib/pager.svelte.ts` | 16, 79-83, 93-99, 126, 146-150, 160-169 | `loadedIds = Set<number>`; keys `favorites` / `playlist:${uuid}`; `removeItem(id)` |
| `lib/dragPayload.ts` | 7-19, 60-79 | `track-id` payload `{id: number}`; `playlistId`/`target.id` |
| `lib/playlists.svelte.ts` | 13-26, 57, 67, 80, 124-142, 244, 278-291, 324, 358-359 | `SvelteMap<number, boolean>` choices, `dedupe(ids: number[])`, `pendingTrackIds` |
| `lib/playlistDrop.ts` | 8-25 | drop-zone key `pl:${uuid}`; refuses the source playlist |
| `lib/playlistArt.svelte.ts` | 12-71 | `SvelteMap<string, string[]>` by playlist uuid; `invalidate("playlist:"+uuid)` |
| `lib/playlistRecency.svelte.ts` | 9-57 | `Record<string, number>` by playlist UUID, persisted |
| `lib/cardActions.ts` | 19-22, 45, 64, 81-92, 115 | `CardTarget` ids (`album:number`, `playlist/mix:string`); `trackToQueueItem` |
| `lib/saveForLater.ts` | 16-65 | builds `String(id)` save references from TIDAL DTOs |

### F.2 `lib/components/`

| File | Lines | What it does |
|---|---|---|
| `QueueRail.svelte` | 59-76, 83, 157, 232-236, 296-305, 420 | row menus by `item.track_id`; `getTrack(item.track_id)` for the playlist picker; `moveBack` compares `items[from].track_id !== payload.id`; drag payload `{id: item.track_id}` |
| `PlayerBar.svelte` | 105, 138, 149-167, 373, 393, 414 | `playSource.fromFor(current.track_id)`; favorites/later/radio by id; drag payload |
| `TrackTable.svelte` | 109, 159, 179-180, 236, 253, 515, 766, 783, 791, 794, 830, 882-887 | `playingTrackId: number` comparison; row key `${track.id}-${index}`; flags by `t.id`; radio/album/artist/later/favorite by id |
| `PageSections.svelte` | 39-46, 64, 119-120, 138, 175 | `Number(item.id)` for the playing mark and flags; `{#each … (item.id)}` |
| `HistoryStats.svelte` | 85, 101, 139-148, 163-175, 203, 215, 235, 248 | album ids by name; track ids for flags/play/radio; artist id for the menu |
| `MediaCard.svelte` | 72, 123, 134 | drag payload `id: Number(item.id)`; playlist covers by `item.id` |
| `InfoPanel.svelte` | 11-24, 45, 54-55, 81 | `info.open(trackId)`; album/artist links from ids |
| `ArtistLinks.svelte` | 24-26 | `{#each artists as artist (artist.id)}`, `onOpen(artist.id)` |
| `ArtistHero.svelte` | 65, 77-85, 129 | `coverUrl(uuid)` + `analyzeCover(uuid)` |
| `Backdrop.svelte` | 18-19 | `coverUrl(current.cover)` |
| `Cover.svelte` | 6-17 | `coverUrl(uuid)` for every cover |
| `FeedTimeline.svelte` | 25-27 | `{#each … (activity.id)}`, route `{album, id: activity.id}` |
| `SearchResultsView.svelte` | 83, 93, 152, 167, 191, 207 | flags by `t.id`; `playingTrackId`; `{#each … (item.id)}` |
| `SearchTopHit.svelte` | 30-49, 68, 85 | routes from hit ids; `playSource.set(..., ids)` |
| `PlaylistPicker.svelte` | 44, 54-55, 192, 204, 211 | per-track `choice(t.id)`; `{#each dupes as t (t.id)}` |
| `PlaylistTree.svelte` | 109-154 | folder/playlist keys; `nav.route.id === entry.id/uuid` |
| `SeekBar.svelte` | 107-112 | waveform seeded by `current.track_id` |
| `TrackInfoHost.svelte` | 14 | `InfoPanel trackId={request.id}` |
| `CatJam.svelte` | 28-32, 79 | compares `beat.track_id === current.track_id` |

### F.3 `views/`

| File | Lines | What it does |
|---|---|---|
| `Album.svelte` | 53, 114-142, 158-198, 219 | `memoryKey album:${id}`; `trackToQueueItem`; album/artist links; favorite/later by album id; `playingTrackId` |
| `Artist.svelte` | 226, 261-267, 309-348, 394, 482-486 | `memoryKey artist:${id}`; play top tracks; favorite/later/radio; playlist links |
| `ArtistAll.svelte` | 93, 182-200, 266 | `memoryKey artist-all:${id}`; play + shuffle |
| `CollectionTracks.svelte` | 54, 105-135, 188 | favorites list; `trackToQueueItem` |
| `History.svelte` | 87-98, 153-154 | history entries → `filterPlayable` + `historyToQueueItem`; `{#each … (started_at-track_id-i)}`; playing compare |
| `Home.svelte` | 78-96, 244-309 | history-derived album/artist `PageItem`s with `String(albumId)` and `artist_refs`; `{#each (item.id)}` |
| `Mini.svelte` | 34, 60 | favorite by `current.track_id` |
| `Mix.svelte` | 78-105, 161 | `trackToQueueItem`; `playingTrackId` |
| `NowPlaying.svelte` | 116-133, 304, 331, 403, 430, 450 | queue index + `track_id` identity for Next up; lyrics/scrobble badges by id; `{#key track.track_id}` blocks; `info.open` caller |
| `Playlist.svelte` | 95, 144, 286, 307, 341-371, 466 | `memoryKey playlist:${id}`; undo rows `{index, track_id}`; `trackToQueueItem` |
| `Playlists.svelte` | 171-270 | folder/playlist keys, routes, drops, recency, play source |
| `Radio.svelte` | 75-81, 102, 128 | tracks → queue; artist links; playing id |
| `SaveForLater.svelte` | 105-138, 163-179, 222-235 | later entries → routes/queue; `playingTrackId`; `entry.item.id` |
| `Purchases.svelte` | 41 | `{#each items as item (item.id \|\| item.title)}` |
| `Explore.svelte` | 442 | `{#each newItems as item (item.id)}` |
| `Profiles.svelte` | 44, 107-112 | profile `artistId` → artist route |
| `App.svelte` | 296-298, 315, 362-374, 478, 498 | `favorite_changed` by id; find current queue index by `track_id`; scrobbled badge by id; synthetic perf queues |
| `lib/RoutedPage.svelte` | 73-79 | page-enter animation key includes `route.id` |

### F.4 `remote/`

| File | Lines | What it does |
|---|---|---|
| `remote/api.ts` | 41-42, 55-73, 84-91 | typed wrappers: `playTrackIds(ids: number[])`, catalog by `id`/`trackId`, favorites by id, `analyzeCover(uuid)` |
| `remote/convert.ts` | 18-30, 32-43, 46-59, 61-73, 75-87, 91-113, 137-198 | `RowTrack` (`id`, `artistId`, `albumId`); `Number(item.id)`; `toQueueItem`; tiles/routes |
| `remote/actions.svelte.ts` | 58, 79-87, 132-138, 163 | `SvelteSet<number>` favorites; album/artist menu routes; `rows.map(r => r.id)` into a TIDAL playlist |
| `remote/routes.ts` | 14-19, 39-43, 69-74 | `RemoteRoute` album/artist `number`, playlist/mix `string`; parses page-item ids |
| `remote/store.svelte.ts` | 216-241 | `queueItem(index)`; pages keyed by page number |
| `remote/queueCache.ts` | 37-39 | index-addressed queue rows |
| `remote/dynamic.svelte.ts` | 11-14 | `analyzeCover(current.cover)` |
| `remote/motion.ts` | 10-11 | `isCoverId` tests a bare dashed UUID |
| `remote/pages/*.svelte` | `Album.svelte:24-40`, `Artist.svelte:12-58`, `NowPlaying.svelte:38-58,138-165,273-281`, `Search.svelte:50-83`, `Playlists.svelte:29-41`, `Queue.svelte:114`, `Mix/Playlist/Feed` (art) | read ids for favorites, links, keys and `playingId` |
| `remote/components/*.svelte` | `TrackList.svelte:24-90`, `Sections.svelte:13-29`, `Lyrics.svelte:14-25`, `MiniBar.svelte:18`, `TrackRow.svelte:31`, `CoverStage.svelte:30`, `Backdrop.svelte:14` | `row.id === playingId`; `{#key}`; cover art |

**Count:** 87 files outside tests — the 29 `lib/` modules and 19 components
listed above, 16 views plus `App.svelte` and `lib/RoutedPage.svelte`, and 21
under `remote/` (8 modules + 6 pages + 7 components). Reproduce with
`Select-String -Path ui\src\**\*.ts,ui\src\**\*.svelte -Pattern 'track_id|trackId|album_id|albumId|artist_refs|artistId|coverUrl'`
and subtract the test files and the non-id consumers (`ContextMenu`,
`CollaboratorsDialog` member ids are user ids, `FolderColorPicker`,
`TabBar`/`Feed` tab ids).

---

## G. Tests that will need mechanical updates

Rust — files constructing a `QueueItem` (a literal, a factory or a spread):
`crates/oxitide-audio/src/queue.rs` (2), `engine.rs` (2),
`crates/oxitide-app/src/commands.rs` (4), `history.rs` (1), `session.rs` (3),
`media_controls.rs` (1), `tray.rs` (1), `autoplay.rs` (3),
`remote/events.rs` (1), `remote/rpc.rs` (1), `scrobble/queue.rs` (1),
`scrobble/mod.rs` (1), `scrobble/lastfm.rs` (1), `scrobble/listenbrainz.rs` (1),
`scrobble/tracker.rs` (1) — 24 sites in 15 files
(`grep -rn 'QueueItem {' crates --include=*.rs` = 40 matches; the other 16 are
the type definition, `From` impls, type annotations and return types). Five sit
outside `#[cfg(test)]`: `queue.rs:8` (the type), `commands.rs:1606`, `:1655`,
`autoplay.rs:93` and `remote/rpc.rs:446`.

`SessionItem` literals: `session.rs:574`, `:1060`. `HistoryRecord` literals:
`history.rs:1400`; `ArtistRef` literals in tests: `autoplay.rs:361`,
`commands.rs:3811`, `:3815`, `history.rs:1186`, `session.rs:727`, `:775`,
`stored_ref.rs:137`; `TrackMeta` literals: `media_controls.rs:406`, `:439`,
`:521`, `discord/presence.rs:184`.

Files that assert on the persisted string shape (they pin `"tidal:<n>"` and will
need their expectations regenerated): `stored_ref.rs:144-185`,
`session.rs` (the version-1-reads tests around `:764-1045`), `history.rs`
(`:1157-1230`, which also pins a legacy `{"id":7,…}` artist and `{"track_id":1}`
line). `crates/oxitide-core/src/refs.rs` already covers the same shapes from the
other side (`:907-984`).

UI — files that build or assert an id literal
(`Select-String -Path ui\src\**\*.test.ts -Pattern 'track_id:|trackId:|album_id:|albumId:'`):
`trackFlags.test.ts` (8), `historyTime.test.ts` (7), `queueLinks.test.ts` (5),
`nameLinks.test.ts` (5), `NowPlaying.test.ts` (4), `homeSuggest.test.ts` (4),
`sortData.test.ts` (3), `radio.test.ts` (3), `remote/helpers.test.ts` (3),
`player.test.ts` (3), `exploreSuggest.test.ts` (2), `remote/store.test.ts` (2),
`undo.test.ts` (2), `player.restore.test.ts` (2), `lyricsStore.test.ts` (2),
`beatClock.test.ts` (1) — 56 literal sites in 16 files. Shared factory:
`lib/test/fakes.ts:5-14` (`queueItem(id = 1)`), which every component test uses.

Non-test harness that will need the same change: `scripts/perf/drive.mjs:120-127`
builds `QueueItem`s (`track_id: t.id`) and `:176`, `:184`, `:514` compare
`current.track_id`. `scripts/perf/check.mjs` reads event kinds and `t_ms` only
(no `track_id`), so it needs no change; `check.test.mjs`'s fixtures use numeric
`track_id` values that stay numbers because they are synthetic JSON, not
`QueueItem`s.

---

## H. Risks and oddities

1. **`AtomicU64 position_track` cannot hold a ref, and `0` is a real id-like
   sentinel.** `engine.rs:289` stores the current track and every comparison
   reads it (`:720`, `:1973`, `:2107`, `:2206`, `:2527`, `:844`). T9 must replace
   it with `Mutex<Option<TrackRef>>` (or `ArcSwap`), keep "no track" as `None`,
   and check every place that relies on `0` meaning none (`:845` writes 0).
   This is not per-sample, so a mutex is fine on the event/session path.
2. **Disk-cache file names are the sharpest incompatibility.** `CacheKey::file_name`
   (`cache.rs:27-34`) and `find_offline` (`:114`) use `u64` decimal, and V2-D24
   promises `tidal:<n>` keeps the 1.x names. A `local:f3k9a` id contains `:`
   (illegal in Windows file names) and a Jellyfin key may contain `/`. T9 needs a
   name encoder: strip `tidal:` for TIDAL refs (identity), and percent/base32/
   hash-escape the rest, with a length bound. Without that, local playback cannot
   cache on Windows.
3. **A ref is not a URL fragment.** MPRIS uses
   `/com/oxitide/track/t{track_id}` (`media_controls.rs:308-310`, used at
   `media_controls_linux.rs:367,424,471`) and Discord uses
   `https://tidal.com/track/{id}` (`discord/presence.rs:71-73`, `:135`). Both
   assume a TIDAL numeric id. T9 must build these only for `tidal:` refs (a
   local track should get no TIDAL button and a path-safe element for MPRIS,
   e.g. base32 of the ref).
4. **Cover handling is split three ways, and V2-D19 changes its type.** Today
   `cover` is a bare CDN uuid or absolute URL. `QueueItem.cover` becomes
   `ArtRef`. Three producers must agree: `media_controls::cover_url`
   (`media_controls.rs:71-82`, no guard), `artwork::url` (`artwork.rs:114-126`,
   TIDAL-host guard) and the RPC `trusted_cover` (`rpc.rs:378-384`). If T9 only
   changes the type and not these, `tidal:<uuid>` reaches them as a literal
   string and the CDN URLs become
   `https://resources.tidal.com/images/tidal:<uuid>/…`, while `url:https://…`
   becomes a bogus uuid path. Order: strip the ref source at each of the three,
   keep the TIDAL host rule, and let `local:` fail closed until M3.
5. **`V2-D34`'s palette row no longer matches the file.** It says keys are a
   TIDAL image UUID and become `tidal:<uuid>`; the code has keyed palettes by
   `"{room}|{uuid}"` since `CACHE_VERSION 6` (`artwork.rs:23`, `:134`). A reader
   that does `key.parse::<ArtRef>()` will throw away every palette (they are
   merely a cache, so it self-heals, but T11's fixture would fail). Decide the
   2.0 key form (`"dark|tidal:<uuid>"` is the minimal change) and record it.
6. **Two persisted files have no V2-D34 row at all:** `cache/album_dates.json`
   (map keys = numeric album ids, `album_dates.rs:43`, `:165`) and the perf
   JSONL (`app/src/perf.rs:200`). Album dates are user-visible sorting data (not
   rebuildable like a palette), so this is a real gap in the legacy table. I
   would add a row (`albums` map keys → `tidal:<n>`) rather than silently drop
   the cache.
7. **`track_ids` is persisted twice with different shapes.** `session.json`'s
   `play_from.track_ids` is `Vec<u64>` written as numbers (V2-D34 prose says read
   as `tidal:<n>`), while `queue[].track_id` beside it is already `"tidal:<n>"`.
   A file can therefore hold both shapes for the same queue. T9 should make
   `PlayFrom.track_ids: Vec<TrackRef>` with a `stored_ref`-style reader, and
   `stored_ref` must stop being TIDAL-only (see 8).
8. **`stored_ref` is TIDAL-only and will reject every new source.** `to_ref`
   hard-codes `"tidal:"`, `into_id` strips only `tidal:` and parses `u64`
   (`stored_ref.rs:16-41`), and the tests explicitly reject `local:abc`
   (`:176-182`). Once the queue and history can carry `local:`/`oxitide:` refs,
   this module must be replaced by core's `Ref` deserializers (which is what
   T1's `refs.rs` is for); otherwise saving a queue with a local track fails the
   whole `session.json` write. This is the single biggest reason the persisted
   step cannot be separated from the queue-type step.
9. **Shared surfaces still call TIDAL-only commands with numeric ids.**
   `History.svelte:87-95` (history → `getTrackFlags`), `QueueRail.svelte:83` and
   `NowPlaying`'s info panel (`TrackInfoHost` → `getTrack`/`getTrackCredits`),
   `PlayerBar.svelte:138` `getTrack(item.track_id)` for the playlist picker, and
   `apply_content_filters` (`commands.rs:2202`) + `session_from_state`
   (`session.rs:347`) inside Rust. Each is a place where T10 must map
   `tidalId(ref)` and disable the action when it is `null`; the Rust ones must
   compare refs, not numbers.
10. **`u64` is used as a `HashMap` key in the engine's hot structures.**
    `CacheKey` (`cache.rs:19-23`, `Hash`, in `in_flight: HashSet<CacheKey>`),
    the beat cache (`engine.rs:191`, a 64-entry `Vec` scan at `:2225`) and
    `position_track` (1). `TrackRef` is `Arc<str> + Eq + Hash + Ord` in core, so
    these compile; the cost is a string hash where a `u64` was hashed. The beat
    cache is the only one scanned per beat window; it should keep an `Arc<str>`
    clone per entry, not re-parse. No per-sample path hashes a ref.
11. **`favorites` is a shared surface built on TIDAL ids.**
    `favorites.svelte.ts` keeps `SvelteSet<number>`; `favorite_changed` carries
    `id: u64` (`remote/events.rs:220`); the three `set_favorite_*` commands take
    numbers. V2-D26's `set_favorite(ref, on)` does not exist yet. T10 can keep
    this working for TIDAL-only data by keying the store on refs and converting
    at the three calls; a local favorite has no path until M3.
12. **The queue's artist/album identity is duplicated in three shapes.**
    `QueueItem.artist_refs` (`{id,name}`), `Track.artists` (`{id,name}`) and
    `PageItem.artist_refs` (`{id,name}`) share one TypeScript interface
    (`api.ts:7`) but must become different shapes (`ArtistLink{ref,name}` vs
    TIDAL `ArtistRef{id,name}`). If T10 only widens the interface, the compiler
    stops protecting either use. Split the names in `api.ts` in the same commit.
13. **A track can appear twice in the queue, so id equality is not row
    identity.** The code already knows this (`NowPlaying.svelte:113-122`,
    `QueueRail.svelte:115`), but `QueueRail.moveBack` compares
    `items[from].track_id !== payload.id` (`:299`) and `TrackTable` compares
    `t.id === playingTrackId` (`:515`, `:766`). Those comparisons still work with
    refs (same track = same ref), but they must not be "improved" into row
    identity during T10; the `queueIndex` in the drag payload is what makes the
    move safe.
14. **The UI's drag payload and menu ids are numbers in places that are easy to
    miss:** `dragPayload.ts:18` (`track-id`), `MediaCard.svelte:123`
    (`Number(item.id)`), `PlayerBar.svelte:167`, `QueueRail.svelte:420`, and the
    remote's `toPageInput` (`remote/convert.ts:91-102`). A missed one is a
    runtime-only failure (`Number("tidal:1")` is `NaN`), which the type checker
    cannot catch because the payload type is hand-written.
15. **No id arithmetic, but plenty of id-derived indices.** Nothing sorts or
    adds ids in Rust. What looks like arithmetic is a queue index:
    `current_index`, `remap_start` (`track_flags.rs:63`,
    `ui/src/lib/trackFlags.svelte.ts:44`) and `queue.findIndex(item =>
    item.track_id === …)` (`App.svelte:315`). Those are index operations and
    need no change beyond the comparison becoming a ref compare.

---

## I. A proposed split for T9

The hard constraint is that `QueueItem`'s field types, the IPC payload and the
UI's `api.ts` all change shape at once at runtime, while the UI's types are
hand-written and will keep compiling because nothing imports the Rust types.
So the workspace can *compile and pass tests* between steps, but the desktop app
is not usable between the queue-type change and T10. My proposal is two Rust
steps plus the UI step, all in one wave; the persisted readers come with step 2
(T11's fixtures then pin them).

### T9a — audio crate and the engine boundary

Files: `crates/oxitide-audio/src/{queue.rs,engine.rs,cache.rs,beat.rs,perf.rs}`
and the compile-forced edits in `crates/oxitide-app/src/{player.rs,commands.rs,
session.rs,history.rs,media_controls.rs,remote/events.rs,remote/rpc.rs,
scrobble/*,autoplay.rs,tray.rs}`. The changes:

- `QueueItem.track_id: TrackRef`, `cover: Option<ArtRef>`,
  `artist_refs: Vec<ArtistLink>`, `album_id: Option<AlbumRef>`; delete the local
  `ArtistRef` and use `oxitide_core::refs::ArtistLink`.
- `StreamResolver::resolve(&self, &TrackRef, Quality)`; `TidalResolver` extracts
  `tidal_id()` and returns `SourceError::Unsupported` for anything else (the
  router is M2; this keeps the engine source-neutral and honest).
- `CacheKey { track_id: TrackRef, … }` with the 1.x-name-preserving encoder from
  H2; `find_offline(&TrackRef, …)`.
- `position_track: Mutex<Option<TrackRef>>`; `PendingSeek`, `PendingPlan`,
  `SessionOutcome`, `BeatClock`, `Window`, `TapState`, `BeatTap` and
  `AudioPerfEvent` ids become refs.
- App: every `QueueItem` construction builds refs from the TIDAL DTO
  (`TrackRef::tidal(track.id)`, `ArtistLink { ref: ArtistRef::tidal(a.id), … }`,
  `track.album.map(|a| AlbumRef::tidal(a.id))`, `ArtRef::from_legacy_str(cover)`),
  and every place that only needs the TIDAL id uses `tidal_id()`.
- `stored_ref` cannot stay as it is: `SessionItem.track_id` becomes a `TrackRef`
  in this step because `From<&QueueItem>` feeds it, and `stored_ref` only reads
  and writes `tidal:<n>` (H8). Do the replacement here — core's ref
  deserializers plus `SessionItem`/`StoredRecord` shape changes — not in step 2.

Landing this alone leaves the UI reading numbers from a string payload; gate it
behind the same wave. Rust gates: `cargo fmt/test/clippy --workspace`.

### T9b — app shared surfaces and persisted data

Files: `crates/oxitide-app/src/{history.rs,track_flags.rs,lyrics.rs,artwork.rs,
album_dates.rs,session.rs,media_controls.rs,discord/*,autoplay.rs,state.rs,
remote/events.rs,remote/rpc.rs,remote/host.rs,commands.rs}` plus the
`stored_ref` relocation if T9a did not take it.

- Persisted readers/writers: session/history refs (already), flags map keys
  `tidal:<n>`, lyrics map keys, palettes keys `"{room}|tidal:<uuid>"`, album
  dates keys (H6), and the new `PlayFrom.track_ids: Vec<TrackRef>`.
- Shared in-memory maps keyed by ref (`TrackFlagsStore`, `AlbumDatesStore`,
  `LyricsService`, `HistoryStore.records` and the stats accumulators,
  `Autoplay`'s `HashSet`, `filter_playable_items`).
- Phone wire: `RemoteTrack.trackId: TrackRef`, `FavoriteChange.id: TrackRef`,
  `QueuePage.items` already follows `QueueItem`; `RemoteCommand` variants for
  the shared methods take refs, the TIDAL-only ones keep numbers.
- Media controls/Discord: `TrackMeta.track_id: TrackRef`, `Sent.track_id:
  Option<TrackRef>`, Discord button only for `tidal:` (H3), MPRIS path encoded
  (H3), `cover_url` strips the ref (H4).
- `get_lyrics`, `analyze_cover`, `get_track_flags`/`get_play_counts` get the
  MIXED treatment from B; `apply_content_filters` and `session_from_state`
  compare refs (H9).
- Rust gates; the new `crates/oxitide-core` ref tests plus the 1.x fixture tests
  (T11) pin the readers.

### T10 — UI (same wave, immediately after T9b; do not ship between them)

Files: `ui/src/lib/api.ts`, `refs.ts` call sites, `nav.svelte.ts` routes,
`artwork.ts` callers, every file in F, and `scripts/perf/drive.mjs` (outside
T10's stated `ui/` scope — the orchestrator should extend it or schedule it).
Must land with T9b because the IPC payload carries strings from T9a on.

The reason to keep the persisted work in T9b rather than a third step: H8
(`stored_ref` is TIDAL-only) means the moment `QueueItem` is a ref,
`session.json` cannot be written for a non-TIDAL track. Splitting the persisted
readers after the queue type would leave the saver broken between branches, and
there is no compile error to catch it. The three-step shape that *does* work
with T9a as written above is: T9a (audio + boundary + `stored_ref`), T9b (app
surfaces + files), T10 (UI). A "persisted data last" cut only works if T9a
temporarily keeps `QueueItem.track_id: u64` and T9b changes it — which is the
one change that cannot be half-done.

Two things I could not determine:

- Whether V2-D34 was meant to cover `cache/album_dates.json` and the perf JSONL,
  or whether the owner considers them outside "1.x records" (they are written by
  1.x and read by 2.0). H6 proposes adding the album-dates row; the perf file is
  a machine record and could stay numeric, but then the reader must not expect
  refs.
- Whether `QueueItem.cover` should hold `ArtRef` or stay a plain string on the
  IPC and be converted by the UI. V2-D19 explicitly says "`QueueItem.album_id` /
  `cover` become `AlbumRef` / `ArtRef`", so I treated the IPC field as an
  `ArtRef`; if the wire keeps the bare string, every consumer in F that calls
  `coverUrl` keeps working unchanged and only the persisted forms change.
