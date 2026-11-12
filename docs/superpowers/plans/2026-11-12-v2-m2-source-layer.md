# V2 M2: the source layer (plan)

- **Date:** 2026-11-12
- **Status:** T13 running. T14–T16 wait for T9a / T9b / T10 of the M0 + M1 plan to land.
- **Spec:** `specs/2026-10-17-oxitide-v2-modular-sources-design.md`: V2-D24, V2-D25, V2-D26,
  V2-D27, V2-D36, §4.2, §4.3. Milestone M2: "Source registry; TIDAL as a source; capability
  DTOs; `StreamSource` enum. Visible change: none."
- **Run as:** `2026-11-12-v2-m0-m1-foundations.md`, "How this plan is run" and "Rules for every
  delegated task" apply unchanged.

## Shape

```
oxitide-core   source (key, kind, status, activity, capabilities), summary types, the traits
oxitide-tidal  unchanged API
oxitide-local  implements the traits (M3)
oxitide-audio  takes a `Resolved` stream from one resolver
oxitide-app    registry + router; `TidalSource` wraps the client; generic commands
```

The engine sees one resolver, the app's router, which dispatches by the ref's source (V2-D24).
TIDAL's pages and catalog commands are not abstracted (V2-D20, V2-D25): the traits carry only
what shared surfaces and generic library views need.

## Tasks

| Task | Scope | Needs |
|---|---|---|
| T13 core: source types, summaries, traits | `crates/oxitide-core/` | — |
| T14 engine: one resolver returning `Resolved` | `crates/oxitide-audio/`, `player.rs` | T13, T9a |
| T15 app: registry, router, `TidalSource`, `[sources]` config, `get_sources` + `source_changed` | `crates/oxitide-app/` | T13, T14, T9b |
| T16 generic commands: `get_track_summaries`, `search_source`, `search_top`, `set_favorite`; remote classification; `api.ts` types | `crates/oxitide-app/`, `ui/src/lib/api.ts` | T15, T10 |

`library_*` commands arrive with the Local source (M3), which implements `Library`.

---

## T13 — core: source types, summaries and traits

**Scope:** `crates/oxitide-core/` only: new modules `source`, `summary`, `library`, re-exports in
`lib.rs`, `Cargo.toml`. Additive: no other crate uses them yet.

**Dependency allowed:** `async-trait` (V2-D27; already in `Cargo.lock` transitively: confirm and
report the version and licence). Core stays free of I/O, runtimes and logging.

### `source`

- `SourceKey` — a validated source instance key (`[a-z][a-z0-9-]{0,31}`, the rule `refs` already
  has), refusing the reserved keys `url` and `oxitide` and `http` / `https`. Cheap to clone;
  `Display`; serde as a plain string that validates on read; `as_str()`; equality with `&str`.
  `Ref::source_key()` is not added: refs keep returning `&str`.
- `SourceKind { Tidal, Local }` — `#[non_exhaustive]`, serde lowercase.
- `SourceState { Ready, NeedsSetup, SignedOut, Offline, Unavailable, Error, Disabled }` — serde
  snake_case (V2-D36), and `SourceStatus { state: SourceState, message: Option<String> }` (the
  message accompanies `Error`, and may explain `Unavailable` / `Offline`).
- `SourceActivity` — `None`, `Scanning { done, total }`, `Indexing { count }`,
  `Analysing { done, total }`; serde internally tagged with `kind`, snake_case.
- `Capabilities { search, library, favorites, lyrics, artwork, tag_editing }` — plain `bool`s,
  serde snake_case, `Default` all false.
- `SourceInfo { key, kind, name, state, message, activity, caps }` — the `get_sources` /
  `source_changed` payload (V2-D25). `message` is omitted when `None`.

### `summary`

The shared shapes every source can produce (V2-D25). Snake_case serde; optional fields are
omitted when empty, never written as `null`:

- `TrackSummary { track: TrackRef, title, artist (display string), artists: Vec<ArtistLink>,
  album: Option<String>, album_ref: Option<AlbumRef>, duration_secs: u32, art: Option<ArtRef>,
  track_number: Option<u32>, disc_number: Option<u32>, year: Option<u32>,
  explicit: Option<bool>, format: Option<AudioFormat>, available: bool }` — `available` is false
  for a local track with no reachable location (V2-D7) and defaults to true on read.
- `AlbumSummary { album: AlbumRef, title, artist (display), artists: Vec<ArtistLink>,
  year: Option<u32>, art: Option<ArtRef>, track_count: Option<u32>, compilation: bool }`.
- `ArtistSummary { artist: ArtistRef, name, art: Option<ArtRef> }`.

### `library`

Request and result types for the generic library views (V2-D41) and search (V2-D11):

- `Page { offset: u32, limit: u32 }`, `Paged<T> { items: Vec<T>, total: u32 }`.
- `AlbumSort { Artist, Title, Year, RecentlyAdded }`, `TrackSort { Title, Artist, Album,
  RecentlyAdded }`, `SortDirection { Ascending, Descending }`.
- `AlbumQuery { sort, direction, genre: Option<String>, page }`,
  `ArtistQuery { include_track_artists: bool, page }`,
  `TrackQuery { sort, direction, filter: Option<String>, page }`.
- `AlbumDetail { album: AlbumSummary, tracks: Vec<TrackSummary> }`,
  `ArtistDetail { artist: ArtistSummary, albums: Vec<AlbumSummary>, tracks: Vec<TrackSummary> }`.
- `FolderEntry` — `Folder { id: String, name: String }` or `Track(TrackSummary)`; the folder id
  is opaque to everything but its source.
- `SearchHits { tracks, albums, artists }`.
- `FavoriteRefs { tracks: Vec<TrackRef>, albums: Vec<AlbumRef>, artists: Vec<ArtistRef> }`.

### Traits

```rust
/// Engine-facing, sync, called on the engine's worker thread (V2-D25).
pub trait Playback: Send + Sync {
    fn resolve(&self, track: &TrackRef, quality: Quality) -> Result<Resolved, SourceError>;
}
pub struct Resolved { pub stream: StreamSource, pub replay_gain: ReplayGain, pub format: Option<AudioFormat> }

#[async_trait] pub trait Metadata: Send + Sync {
    /// One entry per input ref, in order; `None` for a ref the source does not know.
    async fn track_summaries(&self, tracks: &[TrackRef]) -> Result<Vec<Option<TrackSummary>>, SourceError>;
}
#[async_trait] pub trait Search: Send + Sync { async fn search(&self, query: &str, limit: u32) -> Result<SearchHits, SourceError>; }
#[async_trait] pub trait Library: Send + Sync {
    async fn albums(&self, query: &AlbumQuery) -> Result<Paged<AlbumSummary>, SourceError>;
    async fn artists(&self, query: &ArtistQuery) -> Result<Paged<ArtistSummary>, SourceError>;
    async fn tracks(&self, query: &TrackQuery) -> Result<Paged<TrackSummary>, SourceError>;
    async fn album(&self, album: &AlbumRef) -> Result<AlbumDetail, SourceError>;
    async fn artist(&self, artist: &ArtistRef) -> Result<ArtistDetail, SourceError>;
    async fn genres(&self) -> Result<Vec<String>, SourceError>;
    async fn folder(&self, id: Option<&str>) -> Result<Vec<FolderEntry>, SourceError>;
}
#[async_trait] pub trait Favorites: Send + Sync {
    async fn favorite_refs(&self) -> Result<FavoriteRefs, SourceError>;
    async fn set_track(&self, track: &TrackRef, favorite: bool) -> Result<(), SourceError>;
    async fn set_album(&self, album: &AlbumRef, favorite: bool) -> Result<(), SourceError>;
    async fn set_artist(&self, artist: &ArtistRef, favorite: bool) -> Result<(), SourceError>;
}

pub trait Source: Send + Sync {
    fn key(&self) -> &SourceKey;
    fn kind(&self) -> SourceKind;
    fn name(&self) -> String;
    fn status(&self) -> SourceStatus;
    fn activity(&self) -> SourceActivity { SourceActivity::None }
    fn playback(&self) -> &dyn Playback;
    fn metadata(&self) -> &dyn Metadata;
    fn search(&self) -> Option<&dyn Search> { None }
    fn library(&self) -> Option<&dyn Library> { None }
    fn favorites(&self) -> Option<&dyn Favorites> { None }
    /// Derived from the accessors; lyrics, artwork and tag editing stay false
    /// until their traits exist (M5).
    fn capabilities(&self) -> Capabilities { … }
    fn info(&self) -> SourceInfo { … }
}
```

`StreamPlan` keeps its own `replay_gain`; for `StreamSource::Segmented` the engine uses the
plan's and `Resolved.replay_gain` repeats it (state the rule in the doc comment, and test the
helper that builds a `Resolved` from a plan).

### Tests

Every type's JSON pinned with literals (a `SourceInfo` in each state and activity; each summary
with and without its optional fields; `available` defaulting to true); `SourceKey` accept /
reject table (the vectors of `refs`, plus the reserved keys); a fake source with only the
required parts reports all-false capabilities and `None` accessors, one with search and library
reports them; `Arc<dyn Source>` is `Send + Sync` and object-safe; `Metadata::track_summaries`
contract (order and `None`) on the fake.

### Gates

`cargo fmt --all -- --check`; `cargo test -p oxitide-core`;
`cargo clippy -p oxitide-core --all-targets -- -D warnings`;
`cargo check --workspace --locked` after the lock file settles.

---

## T14–T16 (outline; written in full when they start)

- **T14:** `StreamResolver` returns `Resolved`; the engine plays `StreamSource::Segmented` as
  today and reports `Unsupported` for `File` / `Http` until M3's file playback. No behaviour
  change; the T6 rules for touching `engine.rs` apply.
- **T15:** `SourceRegistry` in `AppState` (enabled sources, order, default, from `[sources]`);
  the router is the engine's resolver; `TidalSource` wraps the client (playback, metadata, search,
  favorites) and reports `ready` / `signed_out` / `offline`; `get_sources`, source settings
  commands and the `source_changed` event; a migrated config has TIDAL enabled. The player
  teardown rule (`AGENTS.md`) holds for everything the registry owns.
- **T16:** the generic commands of V2-D26 that TIDAL can already serve, classified for the phone
  remote; `api.ts` gains the types. The UI does not call them yet (M4).
