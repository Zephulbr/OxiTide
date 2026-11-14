# V2 M3: Local plays (plan)

- **Date:** 2026-11-13
- **Status:** complete. T20, T19 and T23 landed 2026-11-14; T21 and T22 2026-11-15. Open before
  the first preview build: `THIRD_PARTY_NOTICES.md` (with the M0–M2 list: tauri-plugin-dialog,
  tauri-plugin-fs, rfd; image's gif/bmp/webp decoders with color_quant, gif, image-webp,
  quick-error, weezl); the M3 smoke with M4's UI (folder dialog, add/remove, the startup open,
  covers in a real webview, SMTC, MPRIS with `playerctl`, a 20,000-track library); **the Linux
  gates have not run on any M3 code** (the WSL2 Ubuntu here is a fresh install without the
  `docs/linux-build.md` prerequisites; the MPRIS change and the scan host's priority block are
  uncompiled on Linux); an audit of existing `#[tauri::command(async)]` commands that block for
  long (AGENTS.md now says such work also goes through `spawn_blocking`; verified in
  tauri-macros 2.7.4 `body_async`); the AAC-in-M4A gapless call (owner). `cargo audit` and
  `npm audit --omit=dev` ran clean on the M3 lockfile (2026-11-15; only the allowed warnings).
  Fixed in review after T22 merged: the SMTC thread waits at most 2 s for a local thumbnail, so
  the player rebuild (which drops the old session inside `auth_restore`) never waits on a queue
  of thumbnail generations.
- **As landed (T22):** the `oxiart` protocol answers by hash only (400 / 404 / 503 / 200
  immutable), serves a cached thumbnail before checking the library, and reads at most 64 index
  rows and 8 files per request. `coverUrl` reaches `convertFileSrc` through
  `__TAURI_INTERNALS__` (the phone bundle may not import `@tauri-apps`); the phone page gets no
  local URL until M4 adds `/api/art`. `local.db` migration 2 indexes `locations.art_id` (an older
  build renames a v2 file aside and rebuilds, by T8's policy). Decoding has explicit limits
  (12,000 px a side, 256 MiB). The startup trim removes every `.tmp` because it runs before the
  Local library opens (nothing writes thumbnails until then). Left as they are: the TIDAL palette
  decode still runs on an async worker (predates V2); `MediaSession::drop` can wait for a
  thumbnail in progress; `LocalArt` does not check whether Local is enabled (a hash is harmless).
- **As landed (T21):** `local.db` in the data root, opened after the startup marks (then the
  `library.db` daily set, last). Decided in review: removing a folder forgets its rows **first**
  and saves the config last (a crash leaves the folder configured; the next scan restores its
  rows); one folder change at a time ("another library folder change is in progress"); add and
  remove are refused while the library is not open; `track_count` counts files, not distinct
  tracks; a folder not yet looked at counts as present; scan priority covers the scan thread
  only (the index writer keeps normal priority). Volume queries run on `spawn_blocking`: the
  agent showed that a `#[tauri::command(async)]` sync function runs on a tokio worker, not a
  blocking pool (tauri-macros `body_async` → `async_runtime::spawn`), so AGENTS.md's "blocking
  work goes in `#[tauri::command(async)]`" deserves a project-wide look (open). The whole-crate
  Linux check did not compile on Windows (`libdbus-sys` needs a Linux pkg-config sysroot); the
  priority block was type-checked alone. Not yet run in the app: the folder dialog, add/remove,
  and the startup open (smoke, with M4's UI).
- **As landed (T23):** `library.db` sits beside `session.json`, backups in `<data root>/backups/`.
  Beyond the plan, decided in review: a missing or empty file with a usable backup is restored
  like a damaged one; orphan `-wal`/`-shm` are moved aside, never applied. A `Newer` or `Lost`
  start writes `library.degraded.json`: daily sets **continue** (replacing "no daily set while a
  warning is set", which would have left new playlists unprotected), and no set from before the
  marker's `since` is deleted while it stands; a restore clears it only when the restored set
  predates `since` and prunes before clearing; `dismiss_warning` is for M4's notice (an open
  `Library` keeps its warning until the next start). The daily set runs last on the startup
  thread. Restore needs the library closed (M4 takes it out of `AppState` first). Not protected:
  `session.parked.json` (V2-D31's list stands). Found, outside T23: `session.rs` `backup()` and
  `Config::load_from` rename a malformed file to `.bak` over an existing `.bak` (a 1.x bug; a
  small fix for `release/1.x`).
- **As landed (T19):** file playback reads through `readahead.rs` (4 MiB ahead, no lock across disk
  I/O, a starved reader shows `buffering`); seeks are sample-exact on the FLAC fixture. V2-D9
  answered: symphonia trims the LAME delay itself, so MP3 needs no parser of ours; AAC in M4A keeps
  1216 extra frames (symphonia ignores edit lists and iTunSMPB), pinned by a test; whether to parse
  iTunSMPB ourselves or wait for symphonia is the owner's call (recommended: wait). A failed file
  ends its track with one `file` error event and is skipped, never replayed by repeat-one.
- **As landed (T20):** the catalog owns its reader thread (the index has none); the trait methods
  are hand-boxed futures (no `async-trait` in `oxitide-local`); `Index::track` reads on a second
  connection so resolve never queues behind a library query; no migration 2 was needed. Decided in
  review, for later tasks: indexing files stay out of folder listings until core's `FolderEntry`
  can express a file without a ref (M4); `NOCASE` sorting folds ASCII only, so non-ASCII titles sort
  by code point until a Unicode collation is registered on the read connections (M4); a file
  replaced in place with the same size and mtime plays under its old ref until the next scan
  re-reads it (accepted: the audio key needs a full read); absent volumes are the scanner's to
  mark (V2-D7), vanished files under a present root the resolver's; T21 rescans a root when its
  volume returns, which also clears copies the resolver marked; a filter matching half of a
  20,000-track library took 81.5 ms against S15's 50 ms, to profile with the V2-D42 corpus.
- **Spec:** `specs/2026-10-17-oxitide-v2-modular-sources-design.md`. Milestone M3: "roots/volumes,
  audio keys, scanner, rebuildable index with locations, `library.db` backup sets + restore +
  unreadable-file policy (V2-D31), file playback with read-ahead, seeking and gapless (V2-D35).
  Visible change: Local plays (behind a setting)."
- **Already on `main` from the M0 + M1 plan:** audio keys (T3), volume identity (T4), tag reading
  (T7), `local.db` and its write path (T8), the scanner (T12). From M2: the source traits (T13),
  the engine's `Playback` seam (T14), the registry and router (T15), the generic commands (T16).
- **Run as:** `2026-11-12-v2-m0-m1-foundations.md`, "How this plan is run" and "Rules for every
  delegated task" apply unchanged.

## Tasks

| Task | Scope | Needs |
|---|---|---|
| T19 engine: play `StreamSource::File` (read-ahead, real seek, gapless, prefetch, missing files) | `crates/oxitide-audio/` | T14 |
| T20 local: the catalog reads, search and track resolution over `local.db` | `crates/oxitide-local/` | T8, T12, T13 |
| T21 app: `LocalSource` in the registry, `[local]` roots, the scan host, folder picker, commands | `crates/oxitide-app/` | T15, T16, T19, T20 |
| T22 app: the local artwork protocol and thumbnails (V2-D30) | `crates/oxitide-app/`, CSP | T20 |
| T23 app: `library.db`, backup sets, restore, unreadable-file policy (V2-D31) | `crates/oxitide-app/` | T8's `db` module |

"Behind a setting" (the milestone's visible change): Local is off until a root is added, and
the UI that adds one is M4; until then T21's commands are the way in.

---

## T19 — the engine plays local files

**Scope:** `crates/oxitide-audio/` (a new module for the read-ahead reader, `engine.rs`,
`decode.rs` / `demux.rs` as needed), `docs/agents/audio.md`. Spec: V2-D9, V2-D35, §4.2.
Guide: `docs/agents/audio.md`.

Today `plan_from_resolved` refuses `StreamSource::File`. After this task the engine plays it:

- **Read-ahead reader** (V2-D35): a `MediaSource` over the file that a background thread keeps
  about 4 MB ahead of the decoder; a seek flushes it and repositions. A slow or sleeping drive
  starves the read-ahead, not the decoder: while it is starved the engine reports
  `PlaybackState.buffering` exactly as it does for a network stall, on the same session and the
  same open device. The thread ends with the stream; nothing it owns blocks a drop inside an
  async context.
- **Seeking:** symphonia's `FormatReader::seek` in accurate mode, not the decode-from-the-start
  path the offline cache uses (that path stays as it is).
- **Gapless:** symphonia's gapless mode for every local file, so encoder delay and padding are
  trimmed where the container records them (MP3 LAME/Xing, M4A `iTunSMPB` / edit lists). The
  V2-D9 open check is answered by a test: the committed 1 s MP3 fixture decodes to exactly its
  source's frame count; if symphonia does not trim it, the test shows by how much and the report
  says so (the fix is a separate decision, not this task).
- **ReplayGain and format:** for a file, the engine uses `Resolved.replay_gain` and
  `Resolved.format` (falling back to the probe for what the source did not know), where a
  segmented plan keeps using the plan's own values. `bit_perfect` and `dsp_stages` follow the
  same rules as today.
- **Prefetch:** at today's prefetch point the next local track is opened, probed and its opening
  pre-read into `TrackStream.pending`, the same shape the HTTP path produces, so gapless
  advances and AutoMix see no difference. No disk cache, no download-ahead, no `AheadGate` for
  files.
- **Missing and failing files:** a file that cannot be opened at resolve or prefetch time is the
  source's business (it answers `Unavailable` and the engine skips, T20). A file that fails to
  open in the engine anyway (gone between resolve and open) and a read error after the
  read-ahead has drained end that track with an error event and move on to the next; no retries
  against a vanished file.
- `Http` stays `Unsupported`.

**Tests:** play a WAV, a FLAC and an MP3 from temp copies of `crates/oxitide-local/tests/fixtures/`
(read them by path; `oxitide-audio` gains no dependency) and check the sample counts; seek to the
middle of a FLAC and check the first frame position; a gapless advance between two local files
has no gap and no overlap in the output; the MP3 frame-count check above; a starved reader (a
test `MediaSource` that blocks) shows `buffering` and recovers; a file deleted after resolve and a
file truncated mid-read each end their track with one error event and the next track plays; the
reader thread is gone after the stream drops. Follow `docs/agents/audio.md` for pacing.

**Rules:** no behaviour change for TIDAL (segmented plans, the cache, offline playback, network
resilience); keep `engine.rs`'s diff to what file playback needs; no new dependencies.

**Gates:** `cargo fmt --all -- --check`; `cargo test -p oxitide-audio` twice;
`cargo test --workspace --no-fail-fast`; `cargo clippy --workspace --all-targets -- -D warnings`.

---

## T20 — Local's catalog reads, search and track resolution

**Scope:** `crates/oxitide-local/` (a new `catalog/` module, read functions in `index/read.rs`,
indexes in a new migration in `index/schema.rs` if the queries need them), its tests. Spec: V2-D6,
V2-D7, V2-D11, V2-D25, V2-D29, V2-D35 ("missing files"), V2-D41, V2-D42 (S15).

`oxitide-local` implements core's traits itself (V2-D24); the app only registers it (T21).

- **`LocalCatalog`** over an `Index` and a `VolumeLookup`, implementing `Playback`, `Metadata`,
  `Library` and `Search` from `oxitide-core`.
- **Blocking reads never run on an async runtime thread** (V2-D23): the async trait methods hand
  their read to the index's own reader thread and await the answer (a oneshot from a crate
  already in `Cargo.lock`, or a small hand-written one; no new dependency).
- **`Playback::resolve(track)`:** the track's locations, primary first, then the other
  available ones; for each, the root resolved through the `VolumeLookup` (cache the resolved
  root paths, refresh on a miss) and the file checked to exist. The first that exists is
  `Resolved { stream: File(path), replay_gain: that location's tags, format: the track's }`. A
  location whose file is gone is marked unavailable in the index (one write) and the next is
  tried (V2-D35); none left is `SourceError::Unavailable` naming the track. An `indexing`
  location has no ref, so it is never asked for.
- **Summaries** follow V2-D6: a track's summary uses its primary location's tags; inside an album
  the tracks are that album's locations, with their own tags. `available` is false when no
  location of the track is available. Art refs come from the location's art.
- **`Library`:** `albums` (sort by artist / title / year / recently added, genre filter, paged),
  `artists` (album artists by default, track artists too with `include_track_artists`, paged),
  `tracks` (sort, text filter, `artist` and `album` filters, paged), `album`, `artist` (its albums;
  its tracks are a `tracks` query), `genres`, and `folder` (roots, then subfolders and files, paged;
  the folder id encodes the root identity and the relative path, opaque to everyone else).
  Indexing locations are listed with `available = false` and no ref only where a list shows
  files (folders); album, artist and track lists show keyed tracks.
- **`Search`:** the FTS table for tracks, and the albums and artists those hits belong to, each
  list capped at `limit`, ranked by FTS rank; a query is escaped for FTS so user text can never
  be FTS syntax.
- **Budgets (S15, V2-D42):** at 20,000 tracks, a filtered track page ≤ 50 ms, a sorted page
  ≤ 150 ms, an album detail ≤ 500 ms (the album open includes the UI; the query must be well
  inside it). An `#[ignore]` test builds a 20,000-location index from synthetic `FileTags` and
  prints each query's time; report the numbers as one machine's, not as budget results.

**Tests:** each `Library` query's order, paging and filters on a small hand-built index; the same
audio on an album and a compilation listed under both with each location's tags; `resolve`
choosing the primary, falling back to an available copy when the primary's file is gone (and
marking it unavailable), and failing with `Unavailable` when none is left, using a fake
`VolumeLookup` where a volume must disappear; FTS escaping (quotes, `*`, `NEAR`, `-`); a read
issued from inside a Tokio runtime does not run on the runtime's thread (assert the thread
name or id); `Metadata::track_summaries` order and `None` for unknown refs.

**Gates:** `cargo fmt --all -- --check`; `cargo test -p oxitide-local`;
`cargo clippy -p oxitide-local --all-targets -- -D warnings`.

---

## T23 — `library.db`, backup sets, restore and the unreadable-file policy

**Scope:** a new `crates/oxitide-app/src/library/` module (`mod.rs`, `schema.rs`, `backup.rs`,
`restore.rs`), `crates/oxitide-app/Cargo.toml` (`oxitide-local` as a dependency, for its `db`
module), `crates/oxitide-local/src/db/mod.rs` (only `pub use rusqlite;`, so the app uses the same
SQLite build), `state.rs` and `main.rs` (open at startup, the daily backup), `config.rs` only for
the paths, `docs/agents/app-shell.md` (persisted files). Spec: V2-D21, V2-D23, V2-D31, V2-D40.

`library.db` is the one database that holds what cannot be rebuilt: OxiTide playlists and local
favorites (and, from M5, tag-health ignores). This task creates it, protects it, and nothing writes
user data into it yet (M4 adds favorites, M5 playlists).

### What to build

- **The file:** `library.db` in the config directory beside `session.json`, opened through
  `oxitide_local::db` with `Synchronous::Full` (V2-D31), on the startup background thread, never on
  the S1 path. `AppState` holds it once it is open; until then (and if it cannot be opened) the
  library is "not ready" and callers get an error, never a blocking wait.
- **Schema v1** (`schema.rs`, migration 1): `favorites` (kind `track|album|artist`, ref, added at,
  and for albums and artists a JSON list of up to five track refs used to re-find them after a
  rename, V2-D12), `playlists` (id = a random UUID as `oxitide:<uuid>`, name, description, created,
  updated), `playlist_entries` (playlist, position, track ref, the `QueueItem`-shaped snapshot as
  JSON, added at; position unique per playlist), `tag_health_ignores` (album ref, issue, created).
  Ids are never reused. Each table's purpose in one comment.
- **Unreadable-file policy for `library.db`** (V2-D31's table, the left column), as data the app
  can show later (a `LibraryWarning` kept in `AppState`):
  - written by a newer build: rename aside as `library.db.newer-v<N>` (T8's helper), start empty,
    warning "written by a newer OxiTide" (the user may restore a backup from Settings, M4);
  - not a database or `quick_check` fails: rename aside as `library.db.corrupt-<ts>`, restore the
    newest backup set whose copy passes `quick_check` automatically, warning with that set's age;
    no usable set: start empty with a warning that playlists and local favorites were lost;
  - nothing is ever deleted; every rename keeps the `-wal` / `-shm` files with the database.
- **Backup sets** (`backup.rs`): a set is `backups/<UTC timestamp>-<reason>/` in the **data root**
  holding a `VACUUM INTO` copy of `library.db` (written as `library.db.tmp`, checked with
  `quick_check`, then renamed), copies of `history.jsonl`, `track_flags.json`, `session.json` and
  `config.toml` (each that exists), and `manifest.json` (`{ version, app_version, schema_version,
  reason, created_at, counts: { favorites, playlists, playlist_entries }, files: [...] }`). The set
  is built in `<name>.partial/` and renamed when complete; a set that fails is removed and logged,
  never half-kept. Reasons: `daily` and the pre-operation ones of V2-D31 (`migration`,
  `forget-missing`, `m3u-import`, `restore`, `playlist-delete`, `carry-over`, `migration-1x`), as an
  enum.
  - **Daily:** on the startup background thread after the library opened, when the newest
    `daily` set is older than 24 h. Not while a `LibraryWarning` is set (an empty or degraded
    library must not push good sets out of retention).
  - **Retention:** the 7 newest `daily` sets and the 5 newest pre-operation sets survive; older ones
    are deleted, oldest first, only after a new set completed. A set whose name or manifest cannot
    be read is never deleted by retention.
  - **Before a schema migration:** the open path takes a `migration` set of the old file before
    migrating it (T8's `db` runs migrations on open; add a hook or check `user_version` first).
- **Restore** (`restore.rs`): `restore(set)` takes a `restore` set of the current state first,
  renames each current file it replaces to `<name>.replaced-<ts>`, copies the set's files in
  (`library.db` from the set's copy; the JSON/TOML files only when asked, default yes), and
  returns what it did; the app restarts afterwards (the command and the restart are M4's UI). A
  restore that fails half-way puts the renamed files back.
- **Listing:** `list_sets()` returns each set's name, reason, time and manifest counts, newest
  first, for the M4 Settings page.

No commands, no UI in this task: the app-side functions and their tests. The M4 tasks add the
commands (classified `NOT_EXPOSED` for the phone).

### Tests (temp directories only)

Open, migrate and reopen; each policy case (newer, garbage, truncated, `quick_check` failure, no
usable backup) with the renamed file kept byte-for-byte and the warning set; a backup set passes
`quick_check` and its manifest counts match; a set that fails half-way leaves no folder; retention
keeps 7 + 5 and never deletes an unreadable set or the only good set; no daily set while a warning
is set; a restore round trip (write rows, back up, change rows, restore, read the old rows), and a
restore that fails midway puts the current files back; `-wal` / `-shm` travel with every rename;
the database is opened off the async runtime.

### Gates

`npm --prefix ui ci`; `npm --prefix ui run build`; `cargo fmt --all -- --check`;
`cargo test --workspace --no-fail-fast`; `cargo clippy --workspace --all-targets -- -D warnings`;
the app crate's test and clippy with `--features release-identity`.

## T21 — Local in the app: folders, the scan host, `LocalSource`

**Scope:** a new `crates/oxitide-app/src/sources/local.rs` (and `sources/scan_host.rs`),
`sources/registry.rs` (register Local), `config.rs` (`[local]`), `state.rs`, `main.rs` (open
`local.db` and start the host on the startup background thread; the dialog plugin; shutdown),
`commands.rs` (the Local commands), `remote/rpc.rs` (classification), `Cargo.toml`
(`tauri-plugin-dialog`), `ui/src/lib/api.ts` (types and wrappers only), `docs/agents/app-shell.md`.
Spec: V2-D7, V2-D8, V2-D23, V2-D31 (the `local.db` column), V2-D36, V2-D37 ("Folder picker"),
V2-D38 (Local's card: what the commands must report).

**Dependency allowed:** `tauri-plugin-dialog` 2.x, called **from Rust only**. No capability in
`crates/oxitide-app/capabilities/` grants the webview any dialog permission: the webview never
names a path (V2-D37). Report its licence and what it adds to `Cargo.lock`.

### What to build

- **`[local]` in `config.toml`:** `roots` (a list of `LibraryRoot`, plain strings as T4 serializes
  them) and `prefer_folder_art` (false). A config without the section has no roots.
- **`local.db`** in the app data root (never on a library volume, V2-D23), opened with T8's
  `Index::open` on the startup background thread, off the S1 path; its outcome
  (`ready` / rebuilt newer / rebuilt corrupt) is logged and kept for M4's notice. Then a
  `LocalCatalog` (T20) over it with `OsVolumeLookup` and the configured roots.
- **`LocalSource`** (`key = local`, `kind = Local`, name "Local files") implements `Source` with
  the catalog's `Playback`, `Metadata`, `Library` and `Search`. It is always registered (after
  TIDAL); a config whose `[sources]` predates it gets it appended, enabled, as T15's registry
  already does for a known source missing from `order`. State (V2-D36): `needs_setup` with no
  roots; `unavailable` when every root's volume is absent; `error` with a message when `local.db`
  could not be opened at all; else `ready`. Activity: `scanning { done, total }` while the scanner
  walks, `indexing { count }` while keys are pending, else `none`. Until `local.db` is open the
  source answers reads with `SourceError::Unavailable("the local library is still opening")`.
- **The scan host:** one thread for the whole process, at the lowest background priority the OS
  offers for both CPU and I/O (Windows: `THREAD_MODE_BACKGROUND_BEGIN`; Linux: the lowest nice
  value for the thread, I/O priority idle where available; say what you used). It runs T12's
  `scan` for all roots at startup (after `local.db` opened), on `local_rescan`, after a root is
  added, and for one root when its volume returns. One scan at a time; a request during a scan
  queues exactly one follow-up. Progress goes to the source's activity and a `source_changed`
  event at most four times a second. Shutdown cancels the scan and does not block exit for more
  than a second (the next scan resumes, T12).
- **Volumes coming and going:** the host checks the configured roots' volumes every 15 s while the
  app runs (`LibraryRoot::resolve`, no file reads). Absent → `set_root_available(root, false)` and
  the state update; back → a scan of that root (which also clears copies the resolver marked).
- **Commands** (all `NOT_EXPOSED` for the phone remote, V2-D26):
  - `local_add_folder()`: opens the native folder picker from Rust, turns the choice into a
    `LibraryRoot` (T4; a network folder is refused with an error naming it), refuses a folder
    already covered by a root (the same root, or one inside / around an existing root), saves the
    config, and starts a scan. Returns the new root's DTO, or `None` when the picker was
    cancelled.
  - `local_roots() -> Vec<LocalRootDto>`: per root an `id` (stable: volume id + path in volume),
    the current absolute path or `null`, the volume label, a badge (`usb` / `this_pc` / `unknown`,
    from `VolumeKind`), `available`, and its track count from the index.
  - `local_remove_root(id)`: removes it from the config, cancels a scan of it, and removes its
    locations from the index (the tracks left with none go with them; this is T8's forget for
    one root).
  - `local_rescan()`, `local_forget_missing()` (T8's forget; the "also drop dangling favorites and
    playlist entries" option is M4's, with `library.db`).
- **Router:** `local:` refs now reach the catalog's `resolve` through the registry; the engine
  plays them (T19). The player itself is still built on TIDAL sign-in (the 1.x lifecycle); a
  local-only app is M4's onboarding.
- **`api.ts`:** `LocalRootDto` and wrappers for the five commands. No UI calls them yet.

### Tests

The `[local]` section's round trip and default; `LocalSource` states through roots added, all
volumes absent (a fake lookup), `local.db` failing to open; the host's queueing (a scan request
during a scan runs exactly one more), its event throttle, and its shutdown bound, with a fake
scanner; the volume poll's absent → present transition triggering exactly one scan of that root;
`local_add_folder`'s refusals (network, already covered, nested both ways) through a seam that
replaces the picker; `local_remove_root` dropping exactly that root's locations; the router
reaching a fake local catalog. The remote classification and `SYNC_COMMANDS` tests pass.

### Gates

As T15, plus the Linux type-check of any `cfg(target_os = "linux")` code you add, reported as
compiled only, or as not compiled when the bundled SQLite's C build stops it.

## T22 — local artwork: the `oxiart` protocol and thumbnails

**Scope:** a new `crates/oxitide-app/src/local_art.rs` (the thumbnail cache and the protocol
handler), `main.rs` (register the protocol; the cache trim on the startup thread),
`sources/local.rs` (hand the handler the open catalog), `artwork.rs` (palettes for `local:` art),
`media_controls.rs` / `media_controls_win.rs` / `media_controls_linux.rs` (local covers),
`tauri.conf.json` (`csp` and `devCsp`), `crates/oxitide-local/src/index/read.rs` and
`catalog/` (one read: where an art hash can be found), `ui/src/lib/artwork.ts` and its test,
`docs/agents/app-shell.md`, `docs/agents/ui.md`. Spec: V2-D30 (all of it), V2-D23, V2-D19.

The index stores each image's content hash (`art.id`, `locations.art_id`, `art_origin`), never
its bytes. An art ref is `local:a<base32 of XXH3-128>` (`tags::artwork::art_ref`).

### What to build

- **Where an image is (`oxitide-local`):** a read `art_sources(&ArtRef, limit)` returning up to
  `limit` available locations that carry that hash, each with its resolved file path and its
  `art_origin` (embedded or folder), primary copies first. It runs on the catalog's reader
  thread like every other read (V2-D23), exposed as an async `LocalCatalog` method.
- **Getting the bytes:** for each source in turn: an embedded cover through
  `tags::artwork::embedded_front_cover(path)`, a folder image through `folder_cover(dir)`; the
  bytes are used only when `art_ref(bytes)` equals the requested ref (a file edited since the
  scan is skipped, never served under the old hash). No source left: not found.
- **Thumbnails (`local_art.rs`):** sizes are exactly the UI's `CoverSize` steps (80, 160, 320,
  480, 640, 1280); any other size is refused. Decode with the `image` crate (already a
  dependency; add features only if a format the scanner accepts needs one, and say which),
  scale so the longer side is the size, never upscale, keep the aspect ratio, encode JPEG
  (quality 85; an alpha channel is flattened on black). Written as
  `cache/art/<hash>-<size>.jpg` through a unique `.tmp` and a rename, so a reader never sees
  half a file and two workers making the same thumbnail cannot collide. The cache folder is
  under the identity's cache directory (the one `cache/track_flags.json` uses).
  - At most `min(4, max(1, cores / 2))` thumbnails are made at once; the rest wait.
  - **Cap:** `cache/art/` is disposable. At startup (startup background thread, after the
    existing cache sweep) it is trimmed oldest-modified first to 80 % of 1 GiB when it is over
    1 GiB; stray `.tmp` files are removed. Nothing else is ever deleted there.
- **The protocol:** `oxiart`, registered with
  `register_asynchronous_uri_scheme_protocol`, so the webview's main thread never waits. The
  path is `/<art id>/<size>`; the handler accepts only an id of the form the scanner writes
  (`a` + the base32 alphabet, exact length) and a size from the list, and answers 400
  otherwise. It never takes a path, a file name or a query from the URL (V2-D30: by hash
  only). Responses: 200 `image/jpeg` with `Cache-Control: max-age=31536000, immutable`
  (content-addressed); 404 when no source has the image; 503 while the library is not open.
  The work (index read, file read, decode, encode) runs off the async runtime's workers (a
  blocking task), never on the main thread.
- **URLs in the UI:** `coverUrl("local:<id>", size)` returns
  `convertFileSrc(`${id}/${size}`, "oxiart")` from `@tauri-apps/api/core`, which builds
  `http://oxiart.localhost/…` on WebView2 and `oxiart://localhost/…` on WebKitGTK. Other refs
  behave as today. The existing `artwork.test.ts` cases for `local:` change; add ones for the
  size steps and an id with characters that need escaping (refused upstream, but the URL must
  still be well-formed).
- **CSP:** `img-src` in both `csp` and `devCsp` gains `oxiart: http://oxiart.localhost`. No
  other directive changes.
- **Palettes:** `analyze_cover` for a `local:` ref uses the 160 px thumbnail from the same
  cache (made if missing), never a network fetch. TIDAL refs are unchanged.
- **SMTC / MPRIS:** a `local:` cover uses the 640 px thumbnail. Windows: the SMTC thumbnail is
  set from the bytes (`RandomAccessStreamReference::CreateFromStream` over an in-memory
  stream; add the `windows` features this needs and list them). Linux: MPRIS `art_url` is the
  thumbnail's `file://` URL. The thumbnail is made off the main thread; a cover that cannot be
  made leaves the session without art, as a TIDAL cover that fails does. `cover_url` keeps
  refusing `local:` refs for anything that would leave the machine (Discord shows the OxiTide
  logo, V2-D30).
- **Not in this task:** the phone remote's `/api/art/<ref>` (M4, with the remote's Local
  support); the Settings toggle for *Prefer folder image* (M4; the scanner already honours
  `[local] prefer_folder_art`).

### Tests

The id and size validation (accepted, refused, never a path); `art_sources` order and the
unavailable-location filter; a hash mismatch skips that source and a later source is served; a
thumbnail never upscales and keeps the aspect ratio; two concurrent requests for one thumbnail
both succeed and leave one file and no `.tmp`; the trim removes oldest first down to the target
and removes stray `.tmp` files, on a temp folder; the handler's status codes (400, 404, 503,
200 with the headers) through a function that takes the request path and returns the response,
without a webview; `coverUrl` for `local:` refs with `convertFileSrc` mocked; the palette path
for a `local:` ref does not touch the network. Images are generated in the tests (the `image`
crate), never committed binaries; files are written to temp folders only.

### Gates

As T21, plus `npm --prefix ui run check` and `npm --prefix ui test`.
