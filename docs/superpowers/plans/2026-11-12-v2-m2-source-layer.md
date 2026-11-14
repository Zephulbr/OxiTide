# V2 M2: the source layer (plan)

- **Date:** 2026-11-12
- **Status:** complete. T13, T14, T15 and T16 landed (2026-11-14). The generic commands are not
  called by the UI yet: M4 moves the search tabs, Top and the hearts onto them.
- **As landed (T16):** `get_track_summaries` and `search_top` return `Result` (Tauri requires it of
  async commands); every generic command routes a source failure through
  `AppState::source_failed`, which expires the TIDAL session on `Auth` only while a login exists;
  `search_top` asks only `ready` / `offline` sources. Album summaries from TIDAL take `year` from
  `releaseDate` and report `compilation: false` (the v1 album payload has no flag).
- **As landed (T15):** the four source commands return the new ordered `Vec<SourceInfo>`;
  `SourceInfo` carries no order or default flag, so a reorder announces every source and a
  default move announces both ends. Only unknown *source keys* survive a `[sources]` rewrite,
  not arbitrary TOML keys (a per-source table would need `#[serde(flatten)]`). An expired TIDAL
  session keeps its client, so a later probe can tell `offline` from `signed_out`.
- **API as landed (T13):** the code in `crates/oxitide-core/src/{source,summary,library}.rs` is
  the reference; it differs from the sketch in section T13 below in four places, all from the
  implementer's review of the draft: the capability accessors are `as_search()` /
  `as_library()` / `as_favorites()`; `Library::folder` takes a `Page` and returns
  `Paged<FolderEntry>`; `ArtistDetail` has no `tracks` (an artist's tracks are a `TrackQuery`
  with its `artist` filter; `TrackQuery` also filters by `album`); the summaries have
  `new(...)` constructors and `Capabilities` is `#[non_exhaustive]`. `Source` has no downcast:
  a caller that needs a source's own API keeps the concrete handle.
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

## T14 — the engine takes its stream from `Playback`

**Scope:** `crates/oxitide-audio/` (the resolver seam in `engine.rs` and its test resolvers,
`fetch.rs` / `seek.rs` only if they name the trait), `crates/oxitide-app/src/player.rs`
(`TidalResolver`), `docs/agents/audio.md`. Spec: V2-D24, V2-D25, §4.2.

The engine's own `StreamResolver` trait goes: the engine holds an `Arc<dyn Playback>`
(`oxitide_core::Playback`), whose `resolve` returns a `Resolved` with a `StreamSource`.

- `StreamSource::Segmented(plan)` plays exactly as today (the plan's own `replay_gain` is the
  one the engine uses). `File` and `Http` are not playable yet: the engine reports
  `Error::Source(SourceError::Unsupported(…))` with a message that names the delivery, through
  one small function that turns a `Resolved` into the plan the engine plays, so M3 has one place
  to extend.
- A `SourceError` from `resolve` becomes `Error::Source` as before; `is_transient` and
  `is_track_unavailable` are untouched.
- `TidalResolver` implements `Playback` and returns `Resolved::from_plan(plan)`.
- Engine tests change mechanically: each test resolver returns `Resolved::from_plan(…)`. One new
  test: a resolver that returns `StreamSource::File` ends in the `Unsupported` error and the
  engine's normal error event, not a panic or a skip loop.

No behaviour change; the rules of T6 for touching `engine.rs` apply (minimal diff, no pacing or
timeout changes). T17 is editing the same file's tests at the same time: keep the test edits to
the resolver impls.

**Gates:** `cargo fmt --all -- --check`; `cargo test -p oxitide-audio` twice;
`cargo test --workspace --no-fail-fast`; `cargo clippy --workspace --all-targets -- -D warnings`;
`cargo clippy -p oxitide-app --all-targets --features release-identity -- -D warnings`.

## T15 — the app's source registry, router and `TidalSource`

**Scope:** a new `crates/oxitide-app/src/sources/` module (`mod.rs`, `registry.rs`,
`router.rs`, `tidal.rs`), `config.rs` (`[sources]`), `state.rs`, `commands.rs` (`build_player`,
the sign-in / sign-out / session-expiry paths, the new commands), `main.rs`
(`generate_handler!`), `remote/rpc.rs` (classification), `player.rs`, `ui/src/lib/api.ts`
(types and wrappers only; nothing calls them yet), `docs/agents/app-shell.md`. Spec: V2-D2,
V2-D11, V2-D24, V2-D25, V2-D26, V2-D36, §4.3. Guide: `docs/agents/app-shell.md`.

**Visible change: none.** The player's lifecycle stays as it is in 1.x: it is built when TIDAL
signs in and rebuilt by `auth_restore`; a local-only app is M4.

### What to build

- **`SourceRegistry`** in `AppState`, created at startup and living for the whole process. It
  holds the sources in order (`Arc<dyn Source>` plus the concrete `Arc<TidalSource>`, since TIDAL's
  own pages keep needing the client: core's `Source` has no downcast on purpose), which ones are
  enabled, and the default. It answers `info(key)`, `infos()` (ordered `Vec<SourceInfo>`),
  `get(key)` and `is_enabled(key)`, and applies the setters below. Reads never block on I/O.
- **`[sources]` in `config.toml`:** `order` (source keys, default `["tidal"]`), `disabled`
  (default empty), `default` (default `"tidal"`). A config without the section (every 1.x and
  preview config today) reads as TIDAL enabled and default. A key this build does not know is
  kept on write, so a later build's source is not dropped by an older one.
- **`TidalSource`** (`key = tidal`, `kind = Tidal`, name `TIDAL`): holds the current client and
  its `TidalResolver` (or none while signed out). It is told about sign-in (`set_client`),
  sign-out and session expiry at the places `AppState` learns about them today.
  - `status()`: `ready` with a client, `signed_out` without one or when the session expired.
    `offline` is not reported yet: say in the doc comment where it would come from.
  - `Playback`: delegates to the current `TidalResolver`; signed out is `SourceError::Auth`.
  - `Metadata::track_summaries`: for `tidal:` refs, the client's track lookup, at most four
    requests in flight, mapped to `TrackSummary` (title, artists as `ArtistLink`s, album ref
    and title, duration, art, track/disc number, explicit, available = true); a TIDAL "not
    found" is `None`; any other source's ref is `None`. Other errors fail the call (core's
    contract).
  - `as_search` / `as_library` / `as_favorites` stay `None` (T16 adds search and favorites).
- **`Router`** implements `Playback` and is what `build_player` gives the engine instead of the
  `TidalResolver`. It looks up the ref's source in the registry: a source this build does not
  have, or one that is disabled, is `SourceError::Unavailable` with a message naming it (the
  engine then skips the track, V2-D36: a disabled source's refs are unavailable); otherwise it
  calls that source's `playback().resolve`. It holds no lock while a source resolves (the engine
  calls it from its worker for the current track, the prefetch and the refresh closure at once).
- **Teardown:** everything the registry owns must be droppable inside an async command, and a
  replaced `TidalResolver` is dropped after the lock that held it is released (`AGENTS.md`,
  "Player teardown").
- **Commands** (V2-D26), in `commands.rs` and `generate_handler!`:
  - `get_sources() -> Vec<SourceInfo>`;
  - `set_source_enabled(key, enabled)`, `set_source_order(keys)`, `set_default_source(key)`:
    config writers (sync, read-modify-write of the config like every other setting). Disabling
    the last enabled source is refused with an error; the default must be an enabled source; an
    order must name each known source exactly once.
  - Phone remote: `get_sources` in `ALLOWLIST`, the three setters in `NOT_EXPOSED`.
- **Event `source_changed`** with one `SourceInfo`, emitted on every change of a source's
  state, activity, enablement, order position or default flag, and on TIDAL sign-in, sign-out
  and session expiry. Emission goes through one function so it can be tested without Tauri.
- **`api.ts`:** `SourceInfo`, `SourceState`, `SourceActivity`, `Capabilities` mirroring core's
  pinned JSON, `getSources`, the three setters, `SOURCE_CHANGED_EVENT`.

### Tests

Router: dispatch to the right fake source; unknown and disabled sources give `Unavailable`
(and the engine's `is_track_unavailable` is true for it); no lock held across a resolve (a
fake that blocks one resolve while another source resolves). Registry and config: the missing
section reads as TIDAL-only; round trip; unknown keys survive; the three setters' refusals.
`TidalSource`: status through sign-in, sign-out, expiry; `track_summaries` with `wiremock`
(order kept, not-found as `None`, a foreign ref as `None`, at most four in flight); playback
while signed out is `Auth`. `source_changed` fires once per change. The remote classification
and `SYNC_COMMANDS` tests pass.

### Gates

`npm --prefix ui ci`; `npm --prefix ui run build`; `npm --prefix ui run check`;
`npm --prefix ui test`; `cargo fmt --all -- --check`; `cargo test --workspace --no-fail-fast`;
`cargo clippy --workspace --all-targets -- -D warnings`; the app crate's test and clippy with
`--features release-identity`.

## T16 — search and favorites on `TidalSource`; the generic commands

**Scope:** `crates/oxitide-app/src/sources/tidal.rs` (and `registry.rs` if a read helper is
missing), `commands.rs`, `main.rs`, `remote/rpc.rs`, `ui/src/lib/api.ts` (types and wrappers;
nothing calls them yet), `docs/agents/app-shell.md`. Spec: V2-D11, V2-D12, V2-D25, V2-D26.

**Visible change: none.** The existing TIDAL commands (`search`, `search_type`,
`get_favorite_ids`, `set_favorite_track` / `_album` / `_artist`) keep their names, DTOs and
behaviour; the UI keeps calling them until M4.

### What to build

- **`TidalSource` implements `Search`** through the client's existing search: tracks, albums
  and artists mapped to the core summaries (the same field rules as `track_summaries`), at most
  `limit` of each. `as_search()` returns it.
- **`TidalSource` implements `Favorites`** through the client's existing favorites calls:
  `favorite_refs` maps the id lists to refs; `set_track` / `set_album` / `set_artist` take a
  `tidal:` ref (anything else is `SourceError::Unsupported`). `as_favorites()` returns it. The
  `favorite_changed` event and the in-memory state the TIDAL commands update today must be
  updated the same way whichever path a favorite is set through: share the code, do not copy it.
- **Generic commands** (V2-D26), all `async` (they do network I/O), each answering from the
  registry:
  - `get_track_summaries(refs: Vec<TrackRef>) -> Vec<Option<TrackSummary>>`: refs grouped by
    source, each group sent to its source's `metadata()` once, the answers put back in input
    order; a ref of an unknown or disabled source is `None`; one source's error fails the call.
  - `search_source(source: SourceKey, query: String, limit: u32) -> SearchHits`: the named
    source's search; a source without search, unknown or disabled, is an error naming it.
  - `search_top(query: String, limit: u32) -> Vec<SourceHits>` with
    `SourceHits { source: SourceKey, hits: SearchHits }`, one entry per enabled source with
    search, in registry order, run concurrently; a source that fails is left out of the answer
    and logged, so one failing source never hides the others (V2-D2).
  - `set_favorite(item: FavoriteTarget, favorite: bool)`, with `FavoriteTarget` an internally
    tagged enum `{ kind: "track" | "album" | "artist", ref }`, dispatched to the ref's source's
    `Favorites`; a source without favorites is an error naming it. (Local favorites live in
    `library.db`, M4; until then only TIDAL has them.)
  - `limit` is clamped in one place (1..=50) before any source is called (`Page`'s rule).
- **Phone remote:** `get_track_summaries`, `search_source`, `search_top` and `set_favorite` in
  `ALLOWLIST` (browsing and likes are in the phone's scope, V2-D26), with their params mapped in
  `remote/rpc.rs` like every other method.
- **`api.ts`:** `TrackSummary`, `AlbumSummary`, `ArtistSummary`, `SearchHits`, `SourceHits`,
  `FavoriteTarget` mirroring core's pinned JSON, and wrappers for the four commands.

### Tests

`wiremock` for TIDAL: search mapping (one of each kind, the limit), favorites refs and each
setter's request; a non-`tidal` ref to a setter is `Unsupported`; `favorite_changed` fires the
same way through `set_favorite` and through the old `set_favorite_track` (shared code). With fake
sources: `get_track_summaries` keeps order across two sources and returns `None` for unknown and
disabled ones; `search_top` leaves out a failing source and keeps the others in registry order;
the limit clamp. The remote classification and `SYNC_COMMANDS` tests pass.

### Gates

As T15.
