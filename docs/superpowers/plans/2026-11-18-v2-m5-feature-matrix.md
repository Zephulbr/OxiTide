# V2 M5: the feature matrix (plan)

- **Date:** 2026-11-18
- **Status:** Planned. Wave 1 (T34, T37) is written in full; later tasks are outlines, written in
  full when each starts (as M4 did). Two agents at a time (three at once hit the API rate limit).
  **T34 landed (2026-11-23)**, see "As landed (T34)" below.
- **Spec:** `docs/superpowers/specs/2026-10-17-oxitide-v2-modular-sources-design.md`, milestone
  M5: "OxiTide playlists + M3U8 (V2-D21/D22); tag health + editor (V2-D33); integrations
  (V2-D13); phone remote art". Decisions: V2-D10, V2-D13, V2-D21, V2-D22, V2-D23, V2-D31, V2-D32,
  V2-D33, V2-D39, V2-D40, V2-D26 (remote classification).
- **Previous:** `2026-11-15-v2-m4-local-ui.md` (M4, all landed 2026-11-18; read its "As landed"
  notes) and `2026-11-13-v2-m3-local-playback.md`. Owner smoke for M3 + M4:
  `notes/2026-11-18-v2-m3-m4-smoke.md`.
- **As landed (T34):** code in `crates/oxitide-app/src/library/playlists.rs`, commands in
  `commands.rs`, types in `ui/src/lib/api.ts` (`OxitidePlaylist`, `OxitidePlaylistEntry`,
  `OxitidePlaylistDetail`, `OXITIDE_PLAYLISTS_CHANGED_EVENT`, `api.oxitidePlaylist*`). All
  commands are async and refuse with a string; times are Unix ms. For **T35**:
  - `oxitide_playlists()` → `OxitidePlaylist[]` (`id`, `name`, `description`, `created_at`,
    `updated_at`, `count`), most recently changed first (every write moves a playlist up).
  - `oxitide_playlist(id, page)` → `{ playlist, entries: { items, total } }`; `items` are
    `{ position, track, snapshot: QueueItem, added_at }`, `total` is the playlist's count; `limit`
    is clamped to 1..=200 like the `library_*` reads. Rows come from the snapshot and never wait
    on a source; an entry whose snapshot is unreadable shows its ref as the title. `position` is
    the row's identity for remove and move (the same track can be in a playlist twice).
  - `oxitide_playlist_create(name, description, items?)`, `_update(id, name?, description?)`,
    `_add(id, items, position?)`, `_remove(id, positions)`, `_move(id, from, to)` → the changed
    `OxitidePlaylist` (with its new count); `_delete(id)` → the backup set's name. Add appends
    unless `position` is given (past the end = the end). Remove takes positions as the page last
    showed them and refuses the whole call when one is not in the playlist. Move puts the entry
    at index `to` (its final place; the ones between shift by one); one entry per call — a
    multi-row drag calls it once per row, in order. Names are trimmed and 1..=200 characters
    (`OXITIDE_PLAYLIST_NAME_MAX`), a description at most 2000, both refused not cut; names need
    not be unique. Items must be tracks (an `oxitide:` or `url:` ref is refused); there is no
    cap on the count (the queue has none); an Autoplay flag is dropped from the snapshot.
  - The delete confirmation should say a backup is taken: every delete takes a `playlist-delete`
    set first and deletes nothing if that fails (the error says so).
  - **Event** `oxitide_playlists_changed`, payload the playlist's ref (string) or `null`. It
    follows every write that changed something; `null` means many playlists may have changed
    (`remove_source` and "forget dangling" took entries out), so refresh the list and any open
    page. A write that changed nothing (an empty add or remove, `from == to`, an update with no
    field) sends none. It reaches the desktop UI only.
  - **Play source:** nothing new on the Rust side (`set_play_source` takes any `PlaylistRef`). The
    UI's `playSource` derives the ref from `route.id` through `playlistRefFromLegacy`, which
    passes an `oxitide:<uuid>` string through and turns a bare UUID into `tidal:<uuid>`. So the
    playlist route for an OxiTide playlist must carry the **full ref** as its `id`
    (`{ name: "playlist", id: "oxitide:<uuid>" }`); TIDAL's keeps the bare UUID. Check
    `playlistRecency().record(id)` (it receives that id) and `legacyPlaylistSource` (TIDAL only).
  - **Hooks (V2-D31):** `remove_source(..., also_delete_data)` and
    `local_forget_missing(also_dangling)` delete the entries in the same transaction as the
    favorites, renumber each playlist they touched and mark it changed. The counts are
    `RemovedSourceDto.playlist_entries` and the new `LocalForgetDto.playlist_entries`. A playlist
    left empty stays. Without the flags, entries stay and show unavailable.
  - **Phone remote:** `oxitide_playlists`, `oxitide_playlist` (page clamped) and
    `oxitide_playlist_add` (at most 5000 items, only a TIDAL cover survives) are allowlisted;
    create, update, delete, remove and move are `NOT_EXPOSED`. No phone UI exists for them.
  - **Open:** retention keeps the 5 newest pre-operation sets across all reasons, so deleting
    several playlists in a row can push an older `forget-missing` or `source-remove` set out;
    a row whose `track_ref` does not parse is left out of a page (never written by this code);
    none of it has run in the app (smoke).

## What M4 and earlier left for M5

- `library.db` already has the M5 tables (`library/schema.rs`, V1): `playlists` (`id` is
  `oxitide:<uuid>`, name, description, created/updated), `playlist_entries` (playlist id,
  `position`, `track_ref`, `snapshot` = the `QueueItem` JSON, `added_at`; `ON DELETE CASCADE`), and
  `tag_health_ignores` (album ref, issue). No code reads or writes playlists or ignores yet.
  `Library::read` / `Library::write` (`library/mod.rs`) run closures on its connections; backup
  sets (`library/backup.rs`) already have `Reason::PlaylistDelete` and count playlist rows; the
  backup and restore calls refuse any thread inside the tokio runtime, including its blocking pool
  (M3 T23 / M4 T26 notes): they run on a plain `std::thread`.
- `remove_source(also_delete_data)` and `local_forget_missing(also_dangling)` (T26) delete
  favorites only; their docs say "flags and playlist entries join in M5". T34 adds the playlist
  entries to both.
- `PlaylistRef` (`oxitide-core/src/refs.rs`) parses `oxitide:<uuid>`; the session's play source
  (`session.rs`, `PlayFrom`) is already an `Option<PlaylistRef>`.
- The UI's playlist picker and drop zone refuse library tracks for TIDAL playlists
  (`picker.notTidalTrack`, T31); V2-D21 makes the picker list OxiTide playlists too (T35).
- Tags are read-only today. `oxitide-local` reads with `lofty 0.25` (`tags.rs`), computes audio
  keys (`audio_key::audio_key(path)`, V2-D32), and has `windows` with `Win32_Storage_FileSystem`.
  `tests/audio_key.rs` already proves a `lofty` tag-only rewrite keeps the key for every 2.0
  format; `tests/tags.rs` shows `lofty` writes ID3v2.3 (`WriteOptions::use_id3v23`).
- Integrations (V2-D13): SMTC/MPRIS with local art (M3 T22) and scrobbling by ref are done.
  Missing for Local: lyrics (embedded → sidecar `.lrc` → the existing lrclib lookup by name; today
  lyrics are TIDAL's plus lrclib), the explicit flag from tags reaching content blocking, Discord's
  logo fallback (check: `discord/presence.rs` falls back to `"logo"` when there is no cover URL),
  and the phone remote: browsing Local and art served by the remote server behind the pairing
  cookie.
- Carried open items (owner or later): the M4 tail tasks (the format line on Rack/mini/Now
  Playing; T30's glossary drafts) may still be landing; the flaky
  `perf::tests::cycle_time_converts_to_real_milliseconds`; Linux gates and CI have not run on
  M3–M4 code; `THIRD_PARTY_NOTICES.md` before the first preview build.

## Tasks

| Task | Area | What | Depends on |
|---|---|---|---|
| T34 | app | OxiTide playlists in `library.db`: commands, events, play source, forget/remove hooks | — |
| T37 | local | The atomic tag write path (V2-D33) and its index update | — |
| T35 | ui | OxiTide playlists UI: sidebar section, playlist page, picker, Save queue as playlist | T34 |
| T36 | app + ui | M3U8 import/export (V2-D22) | T34 (UI part after T35) |
| T38 | app + ui | The tag editor (V2-D39): commands over T37, the modal | T37 |
| T39 | local + app | Tag health checks (V2-D40) and ignores | T37 (one-click fixes) |
| T40 | ui | Tag health page, one-click fixes, sidebar count | T38, T39 |
| T41 | app + ui | Local integrations (V2-D13): lyrics, explicit flag, Discord, phone remote browse + art | — |

Waves: **1** T34 + T37 (disjoint: `oxitide-app/src/library` + commands vs `oxitide-local`).
**2** T35 + T38. **3** T39 + T41. **4** T36 + T40. Each task's full section is written when it
starts, from the landed notes of the ones before it.

---

## T34 — OxiTide playlists (app)

**Scope:** `crates/oxitide-app/src/library/` (a new `playlists.rs` beside `favorites.rs`, plus
`mod.rs` wiring), `commands.rs` (commands and their tests), `main.rs` (`generate_handler!`),
`remote/rpc.rs` (classification), `state.rs` if the library handle needs a helper, the
`remove_source` / `local_forget_missing` paths (`library/favorites.rs` `remove_source_rows`,
`forget_dangling`, and their callers), `ui/src/lib/api.ts` (types and wrappers only; no UI),
`docs/agents/app-shell.md`. Spec: V2-D21, V2-D23, V2-D31, V2-D26.

**Read first, beyond the usual:** M4's "As landed (T25)" and "(T26)" notes, M3's "(T23)", and
`library/favorites.rs` end to end: it is the pattern (async commands that run `Library::read` /
`write` closures; one transaction per change; tests over temp directories with `Fixture`).

### What to build

- **Model:** a playlist is `{ id: PlaylistRef (oxitide:<uuid v4>), name, description,
  created_at, updated_at, count }`; an entry is `{ position, track: TrackRef, snapshot: QueueItem,
  added_at }`. The snapshot is what the row shows when its source is disabled or the ref no longer
  resolves (V2-D21); entries are never dropped because a ref dangles (V2-D31).
- **Commands** (`#[tauri::command(async)]` unless a config writer; the SQLite work never on the
  main thread and never holding a runtime worker — AGENTS.md):
  - `oxitide_playlists()` → the list, newest first by `updated_at`, with counts.
  - `oxitide_playlist(id, page)` → the playlist and one page of entries (paged like the
    `library_*` reads, the same 1..=200 clamp).
  - `oxitide_playlist_create(name, description, items?)` → the new playlist; `items` (QueueItems)
    become its entries in order ("Save queue as playlist" passes the queue).
  - `oxitide_playlist_update(id, name?, description?)`.
  - `oxitide_playlist_delete(id)`: a `playlist-delete` backup set first (plain `std::thread`, as
    T26's admin commands do), then the delete (entries cascade).
  - `oxitide_playlist_add(id, items, position?)` (append by default), `oxitide_playlist_remove(id,
    positions)`, `oxitide_playlist_move(id, from, to)` (or a full `reorder(id, positions)`; pick
    one and say why). Positions stay dense `0..n` after every change, in one transaction.
  - Names: trimmed, 1..=200 characters, refused (not cut) otherwise, like `library_text`;
    duplicate names are allowed (ids differ).
- **Event:** `oxitide_playlists_changed` (payload: the playlist id, or none for the list) after
  every write, so the UI refreshes its sidebar and an open page.
- **Play source:** playing from an OxiTide playlist records its `PlaylistRef` as the session's
  play source exactly as TIDAL playlists do today (read how the UI sets it; no new session shape).
- **Cross-file hooks (V2-D31):** `remove_source(key, also_delete_data = true)` also deletes that
  source's playlist entries (refs with that source) in the same transaction as its favorites, and
  reports the count (`RemovedSourceDto.playlist_entries` exists already). `local_forget_missing(
  also_dangling = true)` also deletes the dangling **local** playlist entries (same "no longer
  resolves" rule as the favorites), after the same backup set. Renumber positions afterwards.
- **Phone remote (V2-D26):** reads (`oxitide_playlists`, `oxitide_playlist`) go in `ALLOWLIST`
  if the remote's existing TIDAL playlist reads are allowlisted (check, and mirror); every write
  `NOT_EXPOSED` unless the matching TIDAL write is allowlisted (say which you mirrored).
- **`api.ts`:** the DTOs and wrappers, mirroring the Rust serde shapes exactly.

### Tests

Create/list/get/update/delete (the delete's backup set exists first, and a refused backup refuses
the delete); add/remove/move with dense positions and paging; a dangling ref still lists with its
snapshot; name validation; the event after each write (behind a seam); `remove_source` and
`forget_missing` deleting exactly that source's / the dangling entries and renumbering; remote
classification and `SYNC_COMMANDS`; nothing on the main thread or the async runtime that reaches
SQLite.

### Gates

`cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets --
-D warnings`, the same two with `-p oxitide-app --features release-identity`, `npm --prefix ui run
check` (api.ts), `npm --prefix ui test`.

---

## T37 — the atomic tag write path (local)

**Scope:** `crates/oxitide-local/` only: a new `tags/write.rs` (or `write.rs`) module, the index
update for a written location (`index/write.rs`), the scanner's leftover-temp cleanup
(`scan.rs`), fixtures and tests, `Cargo.toml` if a `windows` feature is missing,
`docs/agents/audio.md` or a new short section in `app-shell.md` that names the module (say which).
No commands and no UI: T38 calls this. Spec: V2-D10, V2-D32, V2-D33, V2-D39 ("Formats").

**Read first:** M3's plan "As landed" notes for the scanner and index; `tags.rs` (what is read and
how multi-values are split, V2-D29's `"; "`), `audio_key.rs`, and `tests/audio_key.rs` /
`tests/tags.rs` (the fixtures and the ID3v2.3 round trip).

### What to build

- **The request:** `TagChange` — only the fields to write, each `Set(value)` or `Clear`: title,
  artists (multi), album, album artist, track no / total, disc no / total, year (4-digit year or
  ISO date), genres (multi), composer, compilation, comment, front cover (`Set(bytes, mime)` JPEG
  or PNG / `Clear`). Fields not in the change are left exactly as they are.
- **`write_tags(path, change, expected_key) -> Result<WriteReport, WriteError>`**, V2-D33 step by
  step: pre-checks (writable, not read-only, free space ≥ size + margin); copy to
  `.<name>.oxitide-tmp` in the same directory; write the copy with `lofty` and `sync_all`;
  **verify** (re-read: the written fields match; `audio_key(copy) == expected_key`, else reject;
  the copy probes and decodes its first frames with symphonia); **replace** (Windows:
  `ReplaceFileW(original, copy, None, REPLACEFILE_IGNORE_MERGE_ERRORS)`, falling back to
  `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)` after copying attributes and
  creation time when the volume rejects it; Linux: copy mode and best-effort owner, `fsync`,
  `rename`, `fsync` the directory). Any failed step deletes the copy and leaves the original
  byte-identical. A file held without delete sharing: retry with backoff, then a distinct
  `InUse` error.
- **Formats (V2-D39):** FLAC Vorbis comments with multi-values as repeated fields; M4A `ilst`;
  MP3: an existing ID3v2 tag **keeps its version**, a file with none gets **ID3v2.3**; v2.3
  multi-values joined with `"; "`; an existing ID3v1 is updated, never added. Verify `lofty` keeps
  a v2.4 tag at v2.4 (a fixture); if it cannot, use the `id3` crate for MP3 and say so. Other
  formats `lofty` writes (Ogg Vorbis, WAV/AIFF with ID3) best effort; refuse a format you cannot
  verify rather than guess.
- **`meta:` keys** (V2-D32): a file whose key is `meta:` is refused up front (`NotReliable`).
- **Index update (step 6):** a function that updates that location's row after a successful write
  (size, mtime, the re-read tags, art) without rescanning, keeping the audio key; on the writer
  thread like every index write.
- **Leftovers:** a scan removes `*.oxitide-tmp` files it finds in a folder it scans.
- **Playing file:** a Windows test (NTFS temp dir) that opens the file the way playback does
  (`FILE_SHARE_READ | FILE_SHARE_DELETE`; find how the engine opens local files and reuse it),
  replaces it, and shows the open handle keeps reading cleanly. If it does not, report it (T38
  then defers writes to the playing track, V2-D33).

### Tests

Per format (FLAC, MP3 with ID3v2.3 and v2.4 and v1, M4A; plus whatever else you support): each
field set and cleared; multi-values; cover set/clear; untouched fields preserved byte-for-byte in
value; the key unchanged; a forced failure at each step (copy, write, verify, replace) leaves the
original byte-identical and no temp file; a `meta:` file refused; a read-only file refused; the
in-use retry (a handle without delete sharing); the index row updated; the scan removing a
leftover temp file; the open-handle test above (Windows only, `#[cfg(windows)]`).

### Gates

`cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets --
-D warnings`. (No UI change.) The Linux replace path compiles only on Linux: keep it small and
obviously right, and say it is untested here (the Linux gates are an open item).

---

## T35 — OxiTide playlists (ui)

**Scope:** the UI only: a new sidebar section, a new playlist view (or an `oxitide:` branch of
the existing playlist route), the playlist picker and drop zones (`lib/components/
PlaylistPicker.svelte`, `lib/playlists.svelte.ts`), the queue's "Save queue as playlist",
`lib/sourceGate.ts` (`isTidalPage`), `lib/playSource*` / `playlistRecency` where an `oxitide:` id
passes through, new stores/components and their tests, `ui/src/locales/en/*.json` +
`locales/notes/*` (and machine drafts for the shipped languages), `ui/design/` (the section, the
page's states), `docs/agents/ui.md`. No Rust: T34's commands are the whole backend (read its "As
landed" note above; it is the API contract). Spec: V2-D21, V2-D11 (a playlists section of its
own beside the per-source groups; TIDAL playlists stay under TIDAL), V2-D20, V2-D31.

### What to build

- **Store:** one `lib/oxitidePlaylists.svelte.ts` holding the list (`oxitide_playlists`),
  refreshed on `oxitide_playlists_changed` (a ref refreshes that playlist and the list; `null`
  refreshes everything open), started once like `lib/sources.svelte.ts`, with injected deps so
  tests run without Tauri.
- **Sidebar section** "Playlists" beside the source groups (its place in the order follows the
  sidebar's existing group layout; say where you put it), always shown (OxiTide playlists do not
  depend on a source): one row per playlist (name, count), *New playlist*, and the current one
  highlighted. Rail mode shows one icon entry, as the other groups do.
- **Route:** OxiTide playlists use the existing `playlist` route with the **full ref** as `id`
  (`{ name: "playlist", id: "oxitide:<uuid>" }`, T34's note); `RoutedPage` picks the OxiTide view
  for an `oxitide:` id, as it picks Local's album view for a library ref. **`isTidalPage` must
  follow the ref for `playlist`** (today `playlist` is in `TIDAL_ROUTES`, so an OxiTide playlist
  would be replaced by TIDAL's sign-in, and redirected to Settings with TIDAL off). Titles
  (`lib/titles.ts`) and history entries work for it.
- **Playlist page:** the shared `DetailHeader` (name, description, count, a mosaic or the first
  entries' art, *Play*, *Shuffle*) and `TrackTable` (`kind` that fits; rows built from each entry's
  snapshot — a `QueueItem` — once, in a `$derived`, never in the render path). Paging through
  `oxitide_playlist(id, page)` 200 at a time like the Local lists (`lib/libraryPager.svelte.ts` if
  it fits). A row whose source is disabled, or whose ref no longer resolves (ask
  `get_track_summaries` for the page's refs once; `null` = unresolved), dims with "Unavailable"
  and is skipped by every play path (T31's rule, `playableFrom`). Play from a row and Play all
  record the play source as the `oxitide:` ref. Remove (one or a selection, by `position`) and
  reorder by drag through `lib/dragDrop.svelte.ts` (`oxitide_playlist_move`, once per row in order
  for a multi-row drag), with the order on screen updated only from the answer. Rename and edit the
  description; *Delete playlist…* with a confirmation that says a backup is taken first (and the
  error if it fails), then back to the previous page.
- **Picker and drops:** the "Add to playlist" picker lists OxiTide playlists first, then TIDAL's,
  with *New playlist*. Any track (TIDAL or local) can join an OxiTide playlist; a local track can
  still not join a TIDAL one (keep `picker.notTidalTrack`). Dropping tracks on an OxiTide playlist
  row in the sidebar adds them. Items are `QueueItem`s built the way the queue builds them.
- **Save queue as playlist:** in the queue's menu: a name prompt, then `oxitide_playlist_create(
  name, "", queueItems)`, then open the new playlist.
- **i18n and design:** every string through `t()` with notes, machine drafts for the 23 shipped
  languages using the glossary (Playlist!) — the i18n warning count must not rise (219 today);
  per-mode design notes for the section and the page's unavailable rows.

### Tests

The store (list, event with a ref and with `null`); the sidebar section (rows, new playlist,
highlight, drop target); `isTidalPage` with `oxitide:` and TIDAL playlist ids, signed out and off;
the page (header, rows from snapshots, paging, an unavailable row dimmed and skipped by play,
remove, a drag reorder calling move in order, rename, delete with its confirmation and the
failure); the picker listing both kinds and refusing a local track for TIDAL; Save queue as
playlist; the play source recorded as the `oxitide:` ref.

### Gates

`npm --prefix ui run check`, `npm --prefix ui test`, `node scripts/i18n/check.mjs` (no new
warnings), `npm --prefix ui run build`.

---

## Wave 2–4 outlines

- **T35 ui — OxiTide playlists:** written in full below ("T35").
- **T36 app + ui — M3U8 (V2-D22):** export writes local entries as absolute paths (resolved like
  `local_track_file`) and others as `#` comment lines with the snapshot's artist/title; import
  (native file dialog from Rust) takes an `m3u8-import` backup set, resolves each path to a local
  ref (by location, then by audio key), creates an OxiTide playlist, and reports the misses.
- **T38 app + ui — tag editor (V2-D39):** commands over T37 (one file; an album in order; a
  selection), file-by-file with progress events and a final report; favorites renamed by the
  edit updated directly (V2-D12); the modal with every field, ‹multiple›, *Number in order*,
  *Apply cover to all*, *Use folder image*, validation, `meta:` files disabled with the reason.
- **T39 local + app — tag health (V2-D40):** the checks over `local.db` (a read-only query module
  in `oxitide-local`), recomputed after each scan and save; ignores in `library.db`
  (`tag_health_ignores`); commands for the list, ignore/unignore and the one-click fixes' exact
  change (applied through T38's write commands).
- **T40 ui — tag health page:** the Local group's *Tag health* entry with its count, rows (issue,
  album, files), *Fix…* opening the editor pre-filled, one-click fixes showing the change first,
  *Ignore* and the "Ignored" list; the count on Local's Settings card.
- **T41 app + ui — Local integrations (V2-D13):** lyrics for local tracks (embedded → sidecar
  `.lrc` → the lrclib lookup by name); the explicit flag from tags reaching content blocking;
  Discord with text and the logo; the phone remote browsing Local (its `library_*` reads are
  allowlisted already) with art served by the remote server behind the pairing cookie.
