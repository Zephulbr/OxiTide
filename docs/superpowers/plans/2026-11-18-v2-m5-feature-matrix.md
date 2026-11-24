# V2 M5: the feature matrix (plan)

- **Date:** 2026-11-18
- **Status:** **Landed (2026-11-24): every M5 task is on `main`.** Owner smoke:
  `notes/2026-11-24-v2-m5-smoke.md` (open). Each task's full section was written when it started
  (as M4 did); two agents at a time. **T34 landed (2026-11-23)**, see "As landed (T34)" below. **T37 landed (2026-11-23)**, see the
  next line. **T35 landed (2026-11-24)**, see "As landed (T35)" below. **T38 landed (2026-11-24)**,
  see "As landed (T38)" below. **T36 landed (2026-11-24)**, see "As landed (T36)" below. **T41
  landed (2026-11-24)**, see "As landed (T41)" below. **T39 landed (2026-11-24)**, see "As landed
  (T39)" below. **T40 landed (2026-11-24)**, see "As landed (T40)" below: every M5 task has now landed.
- **As landed (T37):** `oxitide-local/src/tag_write/` (`mod.rs` the procedure, `change.rs` the
  request, `apply.rs` per-format writing, `id3v2.rs` the MP3 tag, `verify.rs`, `replace.rs`), plus
  `Index::update_written_location` and small `pub(crate)` hooks in `tags` (`read_as`),
  `audio_key` (`packet_hash`) and `scan` (`choose_located_art`). Decided in review of the code,
  against the brief: (1) **MP3 does not use `lofty`'s writer or the `id3` crate.** Measured:
  `lofty` writes ID3v2.3 only with `use_id3v23` (it writes v2.4 otherwise, so a v2.3 file would be
  converted) and its v2.3 writer drops `TSOP`/`TSOA`/`TSOT`/`TSST`/`TDRL`/`TMOO`/`TDTG` and
  re-encodes every frame, which real iTunes-tagged v2.3 files carry; ID3v2 is edited as raw frames
  (frames of untouched fields byte-identical), ID3v1 still goes through `lofty`. (2) The audio check
  is the expected key **and**, for a FLAC, the packet hash against the original's (the other keys
  are the packet hash): a FLAC key is the STREAMINFO MD5 and a damaged frame does not move it (the test shows `AudioPackets`
  catching it). (3) Formats: FLAC, MP3, M4A, Ogg Vorbis; WAV, AIFF, Opus and the rest are
  `UnsupportedFormat`. (4) `Clear` on the front cover removes every picture. (5) The scan's
  leftover cleanup was already in M3 (`scan/mod.rs`, with a test); T37 shares its suffix and
  asserts the write's copy name is one it recognises, and changes it: a leftover is deleted only
  when `<name>` is confirmed to exist beside it (new `ScanFiles::exists`, default = the
  filesystem); with the original missing or unverifiable the copy is **kept** untouched and reported
  as `FailureKind::LeftoverKept` (a failure entry with the copy's path, not counted in `failed`;
  chosen over a new count because T38 needs the path), and a copy a write of this process is filling
  is skipped. (6) The open-handle test passes: the engine
  opens with `std::fs::File::open`, which shares read, write and delete on Windows, and the
  `ReplaceFileW` lets the old handle keep reading the old file; a handle **without** delete sharing
  gets `ERROR_SHARING_VIOLATION` (32) with both files intact, mapped to `InUse` after the retries.
  So T38 does not need to defer writes to the playing track on Windows. **Not done / open:** the
  Linux replace path (`replace.rs` `unix_impl`, std only) and `statvfs` free-space query are not
  compiled or run (the Linux gates are still an open item); the `MoveFileExW` fallback is tested
  directly on NTFS but no FAT/exFAT volume was available, so the real rejection of `ReplaceFileW`
  by such a volume is unobserved; `ReplaceFileW` error 1176 (original removed, copy not moved) is
  handled by the same fallback but cannot be provoked. T38's API:
  `write_tags_and_index` (or `write_tags` + `record_in_index`) returns a `WriteReport`; errors are
  `WriteError` with enum payloads (`InvalidReason`, `TagProblem`, `TagField`) and no tag values.
  **For T38:** `WriteError::OriginalMissing { copy }` (a replace that removed the original and could
  not restore it) keeps the verified copy; a scan keeps it too (`LeftoverKept`), so nothing deletes
  it, and T38 should offer to rename it into place.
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

- **As landed (T35):** the store `ui/src/lib/oxitidePlaylists.svelte.ts`; rows, availability and the
  reorder plan `lib/oxitidePlaylistRows.ts`; the page `views/OxitidePlaylist.svelte`; the sidebar
  section in `components/Sidebar.svelte`; the picker in `components/PlaylistPicker.svelte` +
  `lib/playlists.svelte.ts`; drops in `lib/playlistDrop.ts`; "Save queue as playlist" in
  `components/QueueRail.svelte`. Design: `ui/design/DESIGN.md` §2.10; notes: `docs/agents/ui.md`.
  What T36 (M3U8 UI) and later work should know:
  - **Route/ref:** the playlist route's `id` is the full `oxitide:<uuid>`; `isOxitidePlaylistRef`
    (`lib/refs.ts`) is the one test. A bare UUID is TIDAL's.
  - **Store:** `oxitidePlaylists` (`list`, `change`, `refresh()`, `create()`, `apply()`, `drop()`).
    After an import that creates a playlist, `oxitidePlaylists.apply(playlist)` puts it first and the
    backend's event refreshes the rest; open it with `nav.goto({ name: "playlist", id: playlist.id })`.
  - **Where an import/export button fits:** the page's header actions (`DetailHeader`'s `actions`
    snippet next to *Edit* and *More*; export belongs in the *More* menu in `openMore`), and the
    sidebar section's head (`.playlist-head` beside `+`) for import. The picker's create step is
    `PlaylistActions.openCreateOxitide`.
  - **Dim rows:** `entryRow(entry, summary)` gives `available`; an M3U8 import report of misses can
    reuse the `oxitide.unavailableCount` stats line style.
  - Sidebar order is the backend's (most recently changed first); a write moves a playlist up.
  - The Rack shell has no sidebar, so its playlists are reached only by making one, a drop toast's
    *Open*, or the default shell (open question).
- **As landed (T38):** the logic is `crates/oxitide-app/src/sources/tag_edit.rs` (its own module,
  not `local.rs`, which is 2,300 lines; tests in `tag_edit/tests.rs`), the four commands are in
  `commands.rs` (`local_tags_read`, `local_tags_pick_cover`, `local_tags_write`,
  `local_tags_restore`; async, `NOT_EXPOSED`), the write gate is `scan_host.rs`'s `WriteGate`, the
  favorites move is `library/favorites.rs`'s `move_after_edit`. UI: `lib/tagEditor.svelte.ts` (state
  and rules, backend injected), `lib/components/TagEditor.svelte`, entry points in `lib/menus.ts`,
  `lib/rowActions.ts`, `TrackTable.svelte`, `PlayerBar.svelte`, `views/LocalAlbum.svelte`; design
  `ui/design/DESIGN.md` §2.11; notes `docs/agents/app-shell.md` and `ui.md`. Decided against the
  brief:
  1. **A job waits for a running scan, and scans wait for it** (`WriteGate`, claimed before
     anything else; a second claim is `busy`). It does not run through `ScanHost::exclusive`: that
     is the scan thread, which runs at background I/O priority (idle class on Linux), so a user's
     save would crawl behind any other disk use. The job runs on its own plain thread
     (`on_plain_thread`, a oneshot reply) at normal priority; the progress event carries
     `waiting: true` while it waits. `ScanHost::index()` is a `Weak` upgrade (a strong one kept
     `local.db` open after the host stopped and broke removing Local).
  2. **Cover:** the change names `{set: {source: "file", token}}`, not a path (the brief's DTO line
     said `path`, the next sentence a token). The picker reads the bytes (≤ 15 MB, JPEG/PNG by their
     bytes, must decode) and keeps the last two behind tokens; a stale token refuses the job with
     `cover_expired` before a file is touched. Retry reuses the token. The preview is a small JPEG
     data URL (`local_art::render`, now `pub(crate)`), and so is the file's current cover in
     `local_tags_read`, drawn from the file itself (the index may have chosen the folder image).
  3. **Title is hidden for several files** (the other fields show the shared value or "Multiple
     values", empty and untouched). **No separate *Apply cover to all*:** with several files the
     cover buttons (*Replace…*, *Use folder image*, *Remove*) act on every file, which is what it
     would do; nothing else in the form needs a per-file cover.
  4. **Error codes** (stable; messages are fixed English text, never built from a `WriteError`'s
     text, no tag value anywhere): `in_use` (`InUse`), `read_only` (`ReadOnly`,
     `FolderNotWritable`), `no_space`, `not_reliable`, `unsupported` (`UnsupportedFormat`,
     `UnsupportedTag`), `verify_failed`, `gone` (`Io` not-found), `original_missing`, `other`; plus
     `invalid` (`InvalidChange`/`NothingToWrite`, with `field` and `reason` identifiers such as
     `date_format`), `stale`, `busy` (`Busy`), `unreadable`, and for a file that did not resolve
     `drive_away`, `not_found`. Job refusals are `"<code>: <message>"`: `busy`, `cover_expired`,
     `invalid_job`, `no_edits`, `duplicate`, `not_local`, `too_many`, `invalid`.
  5. **Restore** keeps `ref → (original, copy, location)` **in memory** when a write ends
     `original_missing`. `local_tags_restore(track)` (the parameter is `track`, like
     `local_track_file`) takes the original's name with `create_new` (`fs::rename` replaces a file on
     both platforms, so "check then rename" would not be "never overwrites"; the empty placeholder is
     the only thing the rename replaces) and answers `original_exists` when the name is taken. After
     a restart Restore is not offered (the scan still keeps the copy as `LeftoverKept`).
  6. **Favorites** move through the existing re-find rule (`refound_sync`: the album/artist most of
     the anchors now belong to, only for a favorite whose ref stopped resolving), in one transaction
     after the job, with `favorite_changed` for the old and the new ref. A favorite on an album that
     still has other tracks stays put. The report also lists `album_moves` (an edited track's album
     ref before → after), which an open album page follows.
  7. **Refresh:** the Local views do not listen to `source_changed` (they load on mount), so
     `tagEditor.onSaved(listener)` is the hook; `LocalTracks`, `LocalAlbums`, `LocalAlbum`,
     `LocalArtists`, `LocalArtist` and `LocalFolders` subscribe. `source_changed` is also emitted at
     the end of a job (`announce`), so the favorites store and the sidebar refresh as after a scan.
  8. **`caps.tag_editing` stays `false`** for Local (nothing reads it, and its tests pin it).
  9. **`oxitide-local` changes, all additive** (no behaviour change to T37's write path): the
     `tags::read_editable` read (composer, comment and the date as `2019` / `2019-05-01`, which
     `pub(crate) read_as` already read), `tag_write::{writable_format, copy_path,
     record_file_in_index}`; `record_in_index`'s art choice moved into a private `located_art` that
     both use, unchanged.
  - **API for T40 (*Fix…*):** `tagEditor.open(refs, { kind?, prefill?: TagChange })` (`lib/
    tagEditor.svelte.ts`). `prefill` is the same `TagChange` the backend takes (`api.ts`); its
    fields start filled and marked touched, so the user reviews and presses Save; a cover may be
    `{set: {source: "folder"}}` or `{clear: true}`. A one-click fix that should not show the modal can
    call `api.localTagsWrite(job, edits)` directly (a job id of its own, one `TagEdit` per file) and
    listen to `LOCAL_TAGS_PROGRESS_EVENT`; the same gate, `busy`, report and favorites move apply.
    `tagEditor.onSaved` fires for both paths only when the modal ran them; a direct call should
    refresh its own views from the report (`saved`, `album_moves`).
  - **Untested / not done:** the real native image dialog (`NativeImagePicker`: tests answer with a
    fixed picker); the Tauri event emission and the commands' wiring through `AppHandle` (the logic is
    tested through `JobEvents`); the editor in the running app (no run was made: layout, focus,
    the chip fields and the Rack shell's mount are checked only by jsdom tests); a job that really
    waits for a scan (the gate is unit-tested with two threads, `run_job`'s `waiting` event is not run
    against a real scan); a favorite **artist** moving (the shared rule is tested for albums; artists
    use the same function); `in_use` on Linux (the test is `#[cfg(windows)]`; `read_only` runs
    everywhere); MP3, M4A and Ogg through the editor (T37 tests them; the app tests use FLAC); 20,000
    files in one job; Restore after the kept copy's drive went away.
  - **Open for the owner:** (a) *Restore* is lost on restart; persisting the kept copy would need a
    place in `library.db` or a state file, which T38 did not add. (b) A track with two copies
    (the same audio in two files) edits only its primary copy; the other keeps its old tags until it
    is edited on its own. (c) A job holds the scan gate for its whole length, so a very long job
    delays the volume poll, which shares the scan thread.

- **As landed (T36, 2026-11-24):** code in `crates/oxitide-app/src/library/m3u8.rs` (the format, pure),
  `sources/playlist_transfer.rs` (+ `playlist_transfer/tests.rs`: the two flows, the dialog trait),
  the commands in `commands.rs`; in `oxitide-local` only `catalog/transfer.rs` (`locations_of`,
  `tracks_at`, `files_of`) and `Index::location_tracks` (additive; nothing of T39's was touched). UI:
  `lib/m3u8Transfer.svelte.ts` (store, context), `components/M3u8Report.svelte`, `Sidebar.svelte`,
  `views/OxitidePlaylist.svelte`, `App.svelte`, `api.ts`; design `ui/design/DESIGN.md` §2.12; notes in
  `docs/agents/app-shell.md` and `ui.md`. Decided against the brief:
  1. **Backup reason:** `Reason::M3uImport` (`m3u-import`) already existed, with its label in Settings
     and `sourceSettings.ts`; it is used as is, not renamed to `m3u8-import`. `library::backup` is now
     `pub(crate)` so the module can name it.
  2. **Nothing resolves → nothing is created.** The report has `playlist: null` and the misses, no
     backup set is taken and no empty playlist is made. A file with no entries at all is refused
     ("lists no tracks"). A long `#PLAYLIST` name is cut to 200 characters, not refused (the file is
     someone else's).
  3. **Order:** read, both bounds, parse and resolve all come **before** the backup, so an import that
     would fail does not use up one of the five kept pre-operation sets.
  4. **New lookups** (the brief allowed them): path → location goes through the volume the path is on
     (`VolumeLookup::locate`, one query per folder) and the configured root, matched exactly; a
     different spelling of a folder's case falls to the audio-key step. Audio key → track needed
     nothing new: `audio_key(path)`, then `track_summaries` (through `LocalSource`, so explicit flags
     are noted) must answer for the track. A file whose audio cannot be read to the end
     (`AudioKeyError::Incomplete`) is a miss: the scan's tag-made key needs tags this path does not
     read.
  5. **Misses:** every line carries a stable `reason` (`remote`, `url`, `path`, `not_found`,
     `unsupported`, `unreadable`, `not_in_library`); the whole list goes to the UI (up to 20,000), the
     dialog shows 200 and counts the rest, and *Copy list* copies **all** of it (`<line>: <text>
     [<label>]`, unlocalised).
  6. **Wiring:** the store is created in `App` and read through Svelte context (like the card
     actions), not threaded as props. A component outside the app simply has no entry point.
  7. **Export** details: UTF-8 without BOM, `\n` line ends, `#EXTINF` only for entries with a path
     (`-1` for an unknown length); an entry without one is a single `# artist - title (why)` comment,
     so a reader never pairs it with the next path. Names, artists and titles are put on one line
     (control characters become spaces). The path is the primary copy's, as `local_track_file` has it;
     an entry whose drive is away, whose file is gone or whose track left the index is a comment with
     that reason. Written to the exact path chosen (no extension is added), atomically (dot-file temp
     beside it, synced, renamed over).
  8. **Accepted on import:** UTF-8 with or without a BOM (invalid bytes → U+FFFD; UTF-16 is not
     detected and would show as misses), `\n` or `\r\n`, `#PLAYLIST:`, `#EXTINF` labels (not carried
     past a plain `#` comment, carried past other `#EXT…` lines), relative paths from the file's
     folder, `.`/`..` folded lexically, backslashes read as separators on Linux when the line has no
     `/`, `file:` URLs (percent-decoded, `localhost`, drive form `/C:/…`; a UNC host only on
     Windows); `http(s)` and other schemes are misses. The strings carried to the UI are fixed text
     with no path; nothing in `m3u8.rs` or `playlist_transfer.rs` logs (a test greps for it).
  9. **Rack shell** has no sidebar, so no import button there (the playlist page's export is there).
  - **Untested / not done:** the real native dialogs (`NativePlaylistFiles`: tests answer with a
    fixed choice) and the Tauri wiring of the two commands; the UI in the running app (jsdom only);
    non-FLAC audio-key matching of a moved file (the test uses FLAC; MP3/M4A/Ogg hash the whole file,
    unmeasured for a large playlist); an import of 20,000 resolvable entries (the bound is tested with
    unresolvable ones); a UNC `file://` host; the Linux builds of the new code (`cfg!`-gated branches
    in `m3u8.rs` are written for both but only run on Windows); a drive with another case or
    8.3 spelling than the index's (falls to the key step by design).
  - **Open for the owner:** (a) *Copy list* is not localised; (b) case-insensitive location matching
    on Windows would make the key step rarer; (c) an import with every line missed leaves no trace
    but the report.
- **As landed (T41):** code in `crates/oxitide-app/src/{lyrics,track_flags,local_art,commands}.rs`,
  `sources/local.rs`, `discord/presence.rs`, `remote/{server,rpc,host,mod}.rs`; the embedded-lyrics
  reader `crates/oxitide-local/src/embedded_lyrics.rs` (its only change to `oxitide-local`: one `mod`
  line in `lib.rs`; no file of T38's was touched); the phone's pages `ui/src/remote/pages/Local*.svelte`
  with `remote/{convert,routes,api,actions.svelte,sources}.ts`; the desktop `lib/localPlayback.ts` and
  `LyricsPanel.svelte`; notes in `docs/agents/app-shell.md` ("Local integrations") and `ui.md`; design in
  `ui/design/DESIGN.md` §4 and `atmosphere/DESIGN.md`. Decided against the brief, and found:
  - **The art id is not hex.** It is `a` + 26 base32 characters (`local_art::valid_id`), and that is
    what the route validates (400 otherwise). The route serves the JPEG thumbnail `LocalArt` makes
    (`image/jpeg` always, not the original bytes with their own MIME), at a size from the desktop's
    six `CoverSize` steps: `GET /api/art/<hash>[?s=<size>]`, default 640. The brief's URL has no size;
    a grid of 48 px tiles would otherwise download a full embedded picture each. Anything else in the
    query is a 400. The route is bounded by its own six slots that a request **waits** for (up to 8 s;
    `<img>` does not retry), not by `rpc_slots`. The order is 401/429 → 400 → 404/503, so an unpaired
    peer learns nothing. A thumbnail already cached is served without the library, as the desktop
    protocol does, so a hash whose last copy left the index can still answer from the cache until the
    cache is trimmed.
  - **The remote could not start a Local track, nor open at all without TIDAL.** `play_tracks` was not
    allowlisted and `actions.play` only knew `play_page_items`; `trusted_cover` would have dropped a
    `local:` cover; and `dispatch` / `events` / `App.svelte` answered "sign in on the PC" for every
    call while TIDAL was signed out. T41 allowlists `play_tracks` (`queue_add`'s bound and cover rule),
    lets `trusted_cover` keep a `local:` cover only as a scanner-form hash, and makes the remote's
    `logged_in` true when another source is enabled and set up (`host.rs`). The phones are not told
    when a source's state changes (only on TIDAL's session changes), so a phone on the sign-in screen
    gets Local on its next snapshot: open question below.
  - **"Which sources are on"** needed no new command: `get_sources` was already allowlisted. The phone's
    Library page reads it and offers Local's pages when Local is `ready`/`unavailable`, and hides TIDAL's
    while TIDAL is `signed_out`/`disabled`.
  - **Lyrics:** the order is embedded → sidecar → lrclib as briefed. `get_lyrics` used to `require_client`
    first, which would have failed local lyrics with TIDAL signed out; it branches on the source now.
    The index's `has_lyrics` does not see an MP3's `SYLT` (the scan reads only `USLT`-style keys), so an
    MP3 is always opened. The reader is a new file (not `tags/mod.rs`, T38's neighbourhood) and was
    written against lofty 0.25.5 (`SYLT` is a `Frame::Binary` there; a `SynchronizedTextFrame` parse). A
    timed `SYLT` in MPEG-frame units or a non-lyrics content type is ignored. The cache stamp is the
    index's size+mtime of the copy plus the sidecar's size and time; a miss lasts 24 h; nothing is
    recorded as a miss while the drive is away. `get_lyrics` reaches lrclib only through the existing
    `lrclib_exact`; the wiremock test asserts the request is the four name/duration parameters.
  - **The desktop lyrics view showed no source at all** (TIDAL's or lrclib's), so there was nothing to
    extend: `LyricsPanel` now has a one-line caption for embedded, file and lrclib lyrics (TIDAL's say
    nothing). It is a small addition to a view the brief did not expect to change.
  - **Content blocking:** the explicit flag is already in `TrackSummary.explicit` (index `l.explicit`).
    Reads that return rows note it in `TrackFlagsStore` (memory, never persisted, never fetched), so the
    sync readers (session saver thread, the remote's `explicit`, the queue commands on the main thread)
    answer without a query. The enforcement points that exist for a ready-made queue are `play_tracks`,
    `queue_add`, `queue_play_next` and `queue_insert`; `play_tracks`/`queue_*` had no filter at all for
    any source, so T41 judges **only** `local:` refs there (TIDAL behaviour is unchanged). The desktop's
    `playLocalRows` also filters (it never did) for the toast and the start index.
  - **Discord:** verified rather than fixed for the cover: `cover_url` refuses `local:`, so the image was
    already the logo; a test with a `local:` **cover** (the old one used a TIDAL cover) pins it. One
    change: the album now rides the hover text whenever there is one (it only did with a TIDAL cover), so
    a local track shows title, artist and album as the brief says.
  - **Left:** the remote's strings that were hard-coded English (`actions.svelte.ts`) now use `t()`;
    `LocalSource` still reports no `lyrics`/`artwork` capability (no trait behind them); a phone cannot
    favorite a Local item or add one to an OxiTide playlist (the heart is hidden); Linux compiled
    nothing here (as before: the gates ran on Windows only).
  - **Untested:** nothing ran in the app or on a phone: the art route runs over a fake session in the
    server tests and over a real index in `local_art`'s tests, but the two are not joined by a test (the
    glue is `host.rs`'s `local_art`, three lines); no real MP3 with a vendor `SYLT`; no drive pulled
    during a lyrics read; the phone pages were exercised by jsdom tests with a mocked RPC, not on a
    phone's browser (`<img>` sends the pairing cookie to its own origin; the page CSP allows `'self'`).
    Open for the owner: tell phones when a source's state changes; whether the explicit flag should
    also apply to `play_track_ids`/`play_page_items`-style TIDAL paths from the phone (it does not today).

- **As landed (T39):** checks in `crates/oxitide-local/src/health/` (`mod.rs` types, `load.rs`, `analyze.rs`,
  `numbers.rs`, `names.rs`, tests beside them); ignores in `crates/oxitide-app/src/library/tag_health.rs`;
  the cache, debounce, recompute and the commands' logic in `sources/tag_health.rs`; commands in
  `commands.rs`; mirrors in `ui/src/lib/api.ts`; notes in `docs/agents/app-shell.md` ("Tag health"). T39
  writes no file and adds no UI. Decided against the brief:
  1. **`tag_health_ignores` already existed.** `library/schema.rs` V1 created it as `(album_ref, issue,
     created_at)`, written by nothing. Schema **V2** renames the columns to `(subject, kind)` (`ALTER TABLE ...
     RENAME COLUMN`, rows and the primary key follow), through the normal path with its `migration` backup set;
     V1 is untouched. The tests that hard-coded version 1 or 2 now derive it from `supported_version()`.
  2. **One row per track, from its primary copy** (what the editor writes); a second copy is not looked at.
     Unavailable files (drive away) are checked too, so an unplugged drive does not make issues vanish; a
     fix for them fails `drive_away` in the job's report.
  3. **Cover.** The index keeps no "has embedded cover", only `art_id` and its origin. `missing_cover` = no
     image at all, **or only the folder's image** (embedded art is chosen first, so folder origin means no
     embedded cover), unless `prefer_folder_art` is on (then folder origin says nothing, and only "no image
     at all" is reported). The *Use folder image* fix covers the files with a folder image. Open: a library of
     `cover.jpg` folders shows many of these; the owner may want it opt-in.
  4. **Files with no album** are grouped by folder (`subject = folder:<hash>`) and get `missing_album`,
     `missing_title`, `missing_artist`, `not_reliable` only (no cover, number or consistency checks).
  5. **`inconsistent_album_artist` is judged on the files of one folder sharing a (normalised) album title**
     (`subject = albumdir:<hash>`, `album = null`): the index splits such files into several albums when
     their album artists differ, so "within one album" never differs. Spelling-only differences are
     `near_duplicate_album_artist` instead. Fix: the commonest value (one clear mode, not "none").
  6. **Near-duplicates:** the loose key is `normalize_name` minus trailing ASCII punctuation (and a few
     Unicode ones) and spaces; a name of only punctuation keeps it. **Album titles are compared within one
     album artist** (or one folder when none), so two artists' "Greatest Hits" are not a pair; the subject is
     `aa:<loose artist>\u{1f}<loose title>` or `dir:<hash>\u{1f}<loose title>`. A group needs two or more
     **spellings** (exact strings) to be an issue. Track artists: variants by credited name, never a fix.
  7. **Number in order.** Order: disc (none = disc 1), the number a file has (none last), file name read
     naturally (`2 - b` before `10 - a`, case ignored), path. *Duplicates*: the whole disc is numbered 1..n and
     only the files whose number changes are listed. *Missing*: the files with no number get the numbers after
     the highest, no existing number moves (unless the disc also has duplicates: then as above). Only the
     **track number** is written. A fix whose number would pass a file's own track total is **not offered**
     (the editor refuses it).
  8. **Totals** are compared only among files that have the number (a total cannot stand without one); track
     totals per disc; a fix that would put a total below a file's number is not offered. A missing value
     (`null`) counts as a value in an inconsistency but is never the value a fix writes. Genres are compared
     as sets (order ignored) and written in the order of the first file that has the commonest set.
  9. **The fix is only the files that change**; `meta:` files are left out and counted in `skipped_meta`; if
     nothing is left there is no fix. *Set album artist* names the artist credited on **more than half** the
     album's files (a file counts an artist once).
  10. **Recompute hooks:** end of a scan with `added + updated + removed > 0`, and the **first scan of every
     run** whatever it found (a restart with an unchanged library fires nothing else); `AppTagEvents::finished`
     (job and restore, no change to T38's job code); `forget_root`, `forget_missing`,
     `forget_missing_and_dangling`. A drive coming or going does not recompute (unavailable files are checked).
     Debounce: quiet 1.5 s, at most 15 s after the first note.
  11. **The pass has its own read-only connection** (not `Index::reader`), so library views are never held, and
     runs on its own thread; the cache holds a report only. `stop_and_release` pauses the service and waits for
     a pass in flight (refusing with a retry message if it overruns 10 s), and resumes it if the removal fails.
     `remove_source` of Local also clears the cache (`count 0`) and deletes every ignore in the same
     transaction as the favorites.
  - **API for T40.** `api.localTagHealth()` → `TagHealth {issues, ignored, count, tracks, computed_at}`
    (Unix ms; `computed_at 0` and everything empty with Local off or not set up); `api.localTagHealthIgnore(subject,
    kind)` / `localTagHealthUnignore(subject, kind)` (both emit the event); event
    `LOCAL_TAG_HEALTH_CHANGED_EVENT = "local_tag_health_changed"`, payload `{count}` (shown issues), after every
    recompute and every ignore change. `TagHealthIssue {kind, subject, album|null, label, files: TrackRef[]
    (album order), values: {value|null, count, files}[] (commonest first; empty for the kinds with none), fix|null}`.
    Kinds (`TagHealthKind`): `missing_title, missing_artist, missing_album, missing_cover, missing_track_number,
    duplicate_track_number, missing_album_artist, inconsistent_album_artist, inconsistent_year,
    inconsistent_genre, inconsistent_disc_total, inconsistent_track_total, near_duplicate_album_title,
    near_duplicate_album_artist, near_duplicate_artist, not_reliable`. Fix: `{kind: most_common_value |
    set_album_artist | number_in_order | most_common_spelling | use_folder_image, value|null, edits: TagEdit[],
    skipped_meta}`; **pass `edits` to `api.localTagsWrite(job, edits)` unchanged** (the shape is pinned by a test
    that reads it with T38's `EditDto` and `prepare`). Issues come ordered by kind then label. *Fix…* opens
    `tagEditor.open(issue.files, {prefill})` with a `TagChange` built from the issue (the fix's change is
    one such value). After a write the backend recomputes by itself (the event follows ~1.5 s later).
    `(subject, kind)` is an issue's identity and what the ignore commands take. **`subject`, `label` and
    `values` are tag values.**
  - **Timing (20,000 tracks, 2,000 albums, ~470 issues; one pass, `health::check` alone):** **295 ms in a
    release build** (`cargo test -p oxitide-local --release --lib health::tests::index::twenty_thousand --
    --ignored --nocapture`), 1.27 s in a debug build, on the owner's Windows machine, one run each. The test is
    `#[ignore]` (a wall-clock assertion would be flaky; building the 20,000-row index alone takes 2 minutes in
    release through the writer); the number is a measurement, not a budget.
  - **Untested / not done:** nothing ran in the app (the event, the real `AppHandle` host, the commands through
    Tauri, a pass against a real scan); the recompute after a *real* tag job is tested through the hook
    (`index_changed`), not by running a job; `remove_source`'s clearing of the cache is not run (the ignores'
    deletion is); a pass on a library with a drive away; Linux compiled nothing. The manifest's `counts`
    (backup sets) do not count the ignores. An ignore whose issue is gone is kept and never cleaned.
  - **Open for the owner:** (a) whether `missing_cover` should include "folder image only" (decision 3); (b)
    whether the Sources badge counts all issues or only some kinds; (c) track artists have no one-click fix by
    design, so *Fix…* is the only path for them.

- **As landed (T40, 2026-11-24):** UI only, no Rust. Store `ui/src/lib/tagHealth.svelte.ts`; pure rules
  `lib/tagHealthIssues.ts`; the fix `lib/tagFix.svelte.ts` + `components/TagFixDialog.svelte`; names
  `lib/fileNames.svelte.ts`; shared failure words `lib/tagFailure.ts`; page `views/LocalTagHealth.svelte`;
  route `local-tag-health` (`nav.svelte.ts`, `titles.ts`, `RoutedPage.svelte`); the sidebar entry and
  Settings row; design `ui/design/DESIGN.md` §2.13 (+ per-mode notes); notes `docs/agents/ui.md`. Decided
  against the brief:
  1. **T38's code → message mapping moved, not copied.** `failureText`, `invalidText` and `jobErrorText`
     left `TagEditor.svelte` for `lib/tagFailure.ts`; both dialogs import them. `tagEditor.notifySaved(report)`
     is new (the listeners were private): the fix dialog calls it when files were saved, so the Local views
     refresh as after the modal's jobs.
  2. **Windowing is a flat list, not `VirtualList`.** Rows open and close, so heights vary and `VirtualList`
     needs a fixed one. The page builds one list of kind headings and the rows of the kinds that are open,
     renders the first 100 and grows by 100 whenever `endReached` fires (the Local lists' pattern). Row state
     (open, folded kind) is keyed by `(kind, subject)`, so the backend's refresh does not collapse the page.
  3. **File titles are read lazily.** The report carries refs only, so an open row and the fix dialog read
     `local_tags_read` for 20 files at a time (`Show 50 more`) and show title, else file name, else "Unknown
     file" (a drive away, a file that cannot be read). An effect names the files of every open row, so a refresh
     that brings new files to an open row names them too. A backend `titles` on the issue would save the reads.
  4. **What *Fix…* prefills** is `fix.edits[0].change` when every edit carries the same change (year, genres,
     album artist, album spelling, totals, folder image). *Number in order* gives each file its own number, so
     it has **no prefill** (the editor's own *Number in order* does the job in one click), and neither has an
     issue with no fix: the editor opens on the issue's files as they are. There is no "focus this field"
     option, so the field the issue is about is not marked.
  5. **The dialog's change is described from `fix.edits[].change`**, field by field (never from the fix's kind
     or `value`): one block when all files get the same, else each file's own value beside its title.
     `fix.edits` goes to `api.localTagsWrite` as the same array (a test checks identity); retry sends the failed
     files' own edit objects. A refused job (`busy`, `too_many`) is a message on the confirmation, which stays
     open; closing is refused while the job runs. *Restore* is offered for `original_missing` (the editor's key).
  6. **States.** "Off" = Local disabled or without folders (from `sources`); "not checked" = Local on and
     `computed_at` 0; "clean" = no issues (ignored ones still listed); a failed read shows the error with
     *Retry*, or above the last good list. The store also re-reads when Local's state changes (T39's notes
     say removing Local clears the cache; that turning it off emits the event was not checked), and counts 0
     while Local is off.
  7. **Settings.** Local's card has a *Tag health* row (`local-tag-health`, in `settingsIndex.ts`) with the
     count and a *Review* button; `Settings` takes an optional `onOpenTagHealth`. The sidebar's count is every
     shown issue (T39's open question (b): all kinds). The Rack shell has no sidebar, so the Settings row is its
     way in.
  8. **i18n.** 64 messages (16 kinds × name and explanation, actions, dialog, states, Settings) with notes;
     machine drafts in all 22 shipped languages through `apply-draft.mjs` (0 invalid each), using the
     glossary's Album, Track and Artist. `check.mjs`: 0 errors, 219 warnings (unchanged); `i18n.test.mjs` 12/12.
     Three languages bend their grammar to satisfy the glossary check (Ukrainian keeps the nominative
     "виконавець", Greek the invariant "κομμάτι", Danish says "nummerets løbenummer", "nummerantal" and
     "nummer-løbenumre"); a reviewer should look at those. A file's own change is shown as a label element and a
     value element (CSS spacing), never one joined string, and a list of names (genres) goes through
     `Intl.ListFormat(i18n.locale)`.
  9. **Smaller points.** Settings' row shows the count sentence only once a check has finished (`view ===
     "ready"`), never "No issues" for a library that has not been checked. `createFileNames` keeps a pending set,
     so rows opened in quick succession do not read a file twice.
  - **Gates:** `check` 887 files, 0 errors; `test` 240 files, 2094 tests; `build` ok; `check.mjs` 0/219;
    `i18n.test.mjs` 12 pass.
  - **Untested / not done:** nothing ran in the app (no layout, container-query breakpoint, focus order,
    contrast or Rack check; jsdom only); the windowing's real `IntersectionObserver` (mocked: the test calls
    `onEnd`); the latency of `local_tags_read` on a large issue or a slow drive; the real timing of the
    backend's recompute after a write (the dialog's report shows first; the page follows ~1.5 s later);
    keyboard and screen-reader use of the folding headings and the row toggles; a drive-away library; the
    drafts are machine output.
  - **Open for the owner:** (a) a `titles` field on `TagHealthIssue` would spare the file reads; (b) *Fix…*
    could focus the issue's field (an `open` option); (c) `not_reliable` rows offer *Fix…*, which opens an editor
    that then says the files cannot be edited (the row could hide it); (d) whether the folded state of kinds
    should persist across runs (it does not); (e) *Fix…* on `missing_cover` prefills the folder image for all of
    the issue's files, though T39's fix covers only those that have one, so the others fail `no_folder_image` in
    the editor; (f) the store reads the whole report on every `local_tag_health_changed` (the event's `count`
    would do for the badge alone), and the boot read starts the backend's first pass as soon as Local is ready;
    (g) a job refusal other than `busy` and `cover_expired` (`too_many`, `no_edits`) shows its code, as the
    editor does.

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
**2** T35 + T38. **3** T39 + T41. **4** T36 + T40. (As run: T35 landed before T38 started, so T41
ran beside T38 and T39 waits for T38's write commands.) Each task's full section is written when it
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

## T38 — the tag editor (app + ui)

**Scope:** `crates/oxitide-app/` (new commands in `commands.rs` + `main.rs`'s `generate_handler!`,
a `local/tag_edit.rs`-style module of their own or under `sources/local.rs` — say which, the phone
remote's `NOT_EXPOSED` for every new command, the favorites update in `library/favorites.rs`),
`ui/` (the modal, its entry points in `lib/menus.ts` / `lib/rowActions.ts` / `LocalAlbum.svelte` /
`LocalTracks.svelte`, `api.ts`, stores and tests), `ui/src/locales/en/*.json` + `locales/notes/*`
(machine drafts for the shipped languages), `ui/design/`, `docs/agents/app-shell.md` and
`docs/agents/ui.md`. Not `oxitide-local` beyond what a command strictly needs (a missing `pub`
re-export is fine; a behaviour change to T37's write path is not: report it instead). Spec:
V2-D39, V2-D33, V2-D32, V2-D12.

**Read first:** T37's "As landed" note (in this plan's header) and
`oxitide-local/src/tag_write/mod.rs` (`write_tags_and_index`, `WriteReport`, `WriteError`,
`IndexedWrite`, `TagChange`/`Edit`/`CoverImage`); `tags/mod.rs` (`FileTags`, what is read);
`commands.rs`'s `local_add_folder` (the Rust-side native dialog, `tauri-plugin-dialog`; no
capability grants the webview a dialog) and `local_forget_missing` (an async command over the local
source and `library.db`); `library/favorites.rs` (album/artist favorites keep anchor track refs,
V2-D12); `lib/dialogs.svelte.ts` / `lib/focusTrap.ts`.

### What to build

- **Read for the editor:** `local_tags_read(refs: Vec<String>) -> Vec<LocalTagsDto>`: for each
  track ref, its location's path is resolved like `local_track_file`, and the file's **full** tag
  set is read from the file (not the index, V2-D29), with its format, whether its key is `meta:`
  (then `editable: false` and the reason), and its embedded front cover as an `ArtRef` (or none).
  A ref that does not resolve or a file that cannot be read is an entry with an error, never a
  failed call. Blocking work on the blocking pool.
- **Write:** `local_tags_write(job: String, edits: Vec<{ref, change}>) -> LocalTagsReportDto`:
  file by file in the given order through `write_tags_and_index` on a thread that is not a tokio
  worker (as the library backup does), a `local_tags_progress {job, done, total}` event after each
  file, then the report: saved refs, and per failed ref its `WriteError` mapped to a stable code
  (`in_use`, `read_only`, `no_space`, `not_reliable`, `unsupported`, `verify_failed`, `gone`,
  `original_missing`, `other`) plus a message with **no tag values**. `original_missing`
  (`WriteError::OriginalMissing { copy }`: the verified copy is the only one left, and scans keep it
  as `FailureKind::LeftoverKept`) gets its own line in the report with *Restore*, a
  `local_tags_restore(ref)` command that renames the kept copy into the original's place only
  while that name is still free (never overwriting), then records it like a write. One job at a time (a second call is refused
  with `busy`); a job does not run while a scan writes the index: it waits for it or is refused —
  pick the one the scanner's locking makes safe and say which. After the job, the UI's local views
  refresh through the event the scanner already emits for index changes (find it; do not add a
  second one unless none fits) and `favorite_changed` where favorites moved.
- **`TagChange` over IPC:** a camelCase DTO mirroring `TagChange` (each field absent = untouched,
  `{set: …}` or `{clear: true}`); the cover is `{set: {source: "file", path}}` from the picker below,
  `{set: {source: "folder"}}` (the file's folder image, V2-D30's names) or `{clear: true}`. The
  webview never sends image bytes or arbitrary paths to read: `local_tags_pick_cover()` opens the
  native dialog from Rust (JPEG/PNG), keeps the chosen file behind an opaque token for the job, and
  returns the token, mime, size and a preview `ArtRef`/data URL; the change carries the token.
- **Favorites (V2-D12):** when a saved edit changes an album's or artist's grouping key (album,
  album artist, artists, compilation), the favorites anchored on the edited tracks move to the new
  album/artist ref directly, in `library.db`, after the job (one transaction), so they never go
  through the "re-found later" path.
- **The modal** (`lib/components/TagEditor.svelte` + a `lib/tagEditor.svelte.ts` store with
  injected deps): opened with a list of refs. A cover panel (the current cover, *Replace…*,
  *Remove*, *Use folder image*) and the fields: Title; Artist(s) and Genre as multi-value chips;
  Album; Album artist; Track no / total; Disc no / total; Year; Composer; Compilation; Comment.
  With several files, a field shows the shared value or ‹multiple› (placeholder, not a value);
  only touched fields go in the change. Helpers: *Number in order* (track numbers 1..n and the
  total from the list's order; per disc when the files carry more than one disc number), *Apply
  cover to all*. Title is hidden or disabled for several files (say which). Validation as V2-D39:
  numbers positive and ≤ their totals, year a 4-digit year or ISO date, a cover over 2 MB warns,
  never resized. `meta:` files are listed disabled with the reason and left out of the job.
  *Save* runs the job with a progress line ("Saving 3 of 12…") and then the report ("11 saved,
  1 in use — Retry"), *Retry* re-running only the failed refs. Esc / Cancel closes without
  writing; closing mid-job is not offered (the job finishes).
- **Entry points:** a local track's *Edit tags…* (row menu and the player's local-file menu where
  *Show in folder* is); a local album's *Edit album tags…* (its tracks in album order); a
  multi-selection in Local Tracks (*Edit tags…* for the selection). TIDAL rows never show it.
  T40's *Fix…* will open the same modal with a pre-filled change: export the opener so it can.
- **i18n and design:** every string through `t()` with notes; machine drafts for the shipped
  languages using the glossary; the i18n warning count must not rise (219 today); the modal's
  states in `ui/design/` (per mode where it differs).

### Tests

Rust: `local_tags_read` (a FLAC fixture, a `meta:` file, an unresolved ref); the job over T37's
fixtures (all saved; one in use → `in_use` with the others saved; progress events in order;
`busy`); the DTO → `TagChange` mapping (absent / set / clear per field, cover sources, a stale
token refused); a favorite album moving to the new ref after an album rename; the remote
classification test. No real app data folders: the library and index tests' temp fixtures. UI: the
store (shared / ‹multiple› values, only touched fields in the change, *Number in order* with one
and two discs, validation); the modal (fields, cover panel, a `meta:` file disabled, progress,
the report and *Retry* re-running only failures); each entry point shown for local and hidden for
TIDAL.

### Gates

`cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`, `cargo clippy --workspace
--all-targets -- -D warnings` (and the app crate's with `--features release-identity`), `npm
--prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`, `node
scripts/i18n/check.mjs` (no new warnings), `node --test scripts/i18n/i18n.test.mjs`.

---

## T41 — Local integrations (app + ui)

**Scope:** `crates/oxitide-app/` (`lyrics.rs`, `track_flags.rs` and where content blocking reads
it, `discord/presence.rs`, `remote/server.rs` + `remote/rpc.rs`, `artwork.rs` / `sources/local.rs`
for the art bytes), `oxitide-local` only for a read it lacks (a track's embedded lyrics), `ui/src/remote/`
(the phone remote's pages) and `ui/src/lib/` where the desktop shows a lyrics source, locales
(`app` and `remote` namespaces, notes, machine drafts), `ui/design/`, `docs/agents/app-shell.md`.
Not the tag editor's files (T38 runs in parallel: `tag_write/`, the editor modal and its
commands). Spec: V2-D13 (the Local column), V2-D30 (art served by hash only), V2-D26 (remote
classification).

**Read first:** V2-D13's table; `lyrics.rs` (TIDAL first, then lrclib by metadata, the disk
cache; its test "another source has none" pins today's behaviour and changes with this task);
`track_flags.rs` (explicit/AI flags, `is_blocked`, `filter_action`); `discord/presence.rs` (the
`logo` fallback); `remote/server.rs` (router, the pairing cookie check on `/api/rpc` and
`/api/events`), `remote/guard.rs`, `remote/rpc.rs` (`library_*` are already in `ALLOWLIST`);
`artwork.rs` (`LocalArt`, the `local:` palette) and the desktop's custom art protocol;
`oxitide-local`'s index (`explicit`, `has_lyrics` per location) and `tags/mod.rs`.

### What to build

- **Lyrics for local tracks:** embedded lyrics first (ID3 `USLT`/`SYLT`, Vorbis `LYRICS` /
  `UNSYNCEDLYRICS`, MP4 `©lyr`; synced when they carry LRC timestamps), then a sidecar `.lrc`
  beside the file (same stem; `parse_lrc`), then the existing lrclib lookup by artist / title /
  album / duration. The file is read on the blocking pool, only when `has_lyrics` says there is
  something or a sidecar exists. The DTO's `source` gains `"embedded"` and `"file"`; the desktop's
  lyrics view shows the source where it shows lrclib's today. Nothing about a local track is sent
  anywhere except lrclib's name lookup (as for TIDAL tracks today); no path, no id. The disk cache
  keys local entries so a tag edit (T38) or a new sidecar is seen (e.g. by the location's mtime),
  and caches no lrclib miss forever for them.
- **Content blocking:** a local track's explicit flag comes from its index row (`rtng`,
  `ITUNESADVISORY`, already read by the scanner): `is_blocked` and the queue filters treat it like
  TIDAL's; there is never an AI flag for a local track and nothing is fetched for one. Find where
  flags are looked up for queue items and play paths, and make a `local:` ref answer from the
  index (cheaply: no per-row SQLite query in a render path).
- **Discord:** a local track shows its text (title, artist, album) with the OxiTide logo, never a
  file path or a `local:` hash URL. Verify today's code already does this (the `cover_url` of a
  `local:` art is `None`?) and pin it with a test; fix it if not.
- **Phone remote art:** `GET /api/art/<hash>` on the remote server, behind the same paired-device
  cookie check as `/api/rpc` (an unpaired request gets 401 and no bytes), serving only an image the
  Local index knows by that content hash (never by path, never a TIDAL URL), with its MIME type,
  `Cache-Control: private, max-age=…, immutable` and `X-Content-Type-Options: nosniff`. The
  remote UI's cover helper builds this URL for a `local:` `ArtRef` and keeps TIDAL's CDN URLs.
  Rate-limit or bound it like the other routes; no directory listing, no traversal (the hash is
  validated as hex of the expected length).
- **Phone remote browse:** the remote UI gains Local pages when the Local source is on: Albums
  (grid, paged), an album (its tracks; *Play*, *Add to queue*, play from a row), Artists and an
  artist (its albums), using the allowlisted `library_*` reads. Rows and covers as the remote's
  TIDAL pages draw them; strings in the `remote` namespace. If the remote does not know which
  sources are on, add the smallest read that tells it (classified in `ALLOWLIST`).
- **i18n and design:** every new string through `t()` with notes; machine drafts for the shipped
  languages using the glossary; the warning count must not rise (219 today); design notes for the
  remote's new pages.

### Tests

Lyrics: embedded synced and plain (FLAC, MP3, M4A fixtures), sidecar `.lrc`, lrclib fallback for a
local track (wiremock), the order between them, a cache entry refreshed after the file's mtime
changes. Flags: a local explicit track blocked with *Block explicit* on and not otherwise, no fetch
for it. Discord: a local track's activity (text, logo, no path). Remote: `/api/art/<hash>` paired
(200, MIME, headers), unpaired (401), unknown hash (404), a malformed hash (400), never a path;
the remote's Local pages (albums, album play/queue, artists) with mocked RPC; the cover URL helper
for `local:` and `tidal:` art. The remote classification test.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's test and clippy with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix
ui run build`, `node scripts/i18n/check.mjs` (no new warnings), `node --test
scripts/i18n/i18n.test.mjs`.

---

## T39 — tag health (local + app)

**Scope:** `crates/oxitide-local/` (a new read-only `health/` module over the index, its tests),
`crates/oxitide-app/` (the ignores in `library.db` with a schema migration, the commands, the
recompute hooks, the remove-source hook, `remote/rpc.rs` `NOT_EXPOSED`), `ui/src/lib/api.ts` (the
DTO mirrors and `api.*` calls only; **no UI**, T40 builds the page), `docs/agents/app-shell.md`.
Not T41's files (it runs in parallel: lyrics, track flags, Discord, the remote server and pages).
Not T37's write path or T38's job code beyond calling them. Spec: V2-D40, V2-D32, V2-D39.

**Read first:** V2-D40 (the checks, rows, one-click fixes, ignores, recompute); "As landed
(T38)" in this plan's header (`TagChange` as the backend takes it, `api.localTagsWrite`, the
error codes, `tagEditor.open(refs, {prefill})`); `oxitide-local`'s `index/` (`read.rs`, the
schema: locations, tracks, albums, artists, `track_artists`, art) and `tags/group.rs` (the
normalisation albums are grouped by); `library/schema.rs` (how `library.db` migrates, with its
pre-migration backup) and `library/favorites.rs` (`remove_source_rows`, which a source removal
calls).

### What to build

- **The checks** (`oxitide-local/src/health/`), one pass over the index, read-only, on a reader
  connection: per album — missing title / artist / album / cover / track numbers (rows list the
  files); missing album artist on an album with more than one track artist; inconsistent album
  artist, year, genre, disc total or track total within the album; duplicate track numbers on one
  disc; across the library — near-duplicate album titles, album artists and artists that differ
  only by case, surrounding whitespace or trailing punctuation (`Beatles` / `beatles ` /
  `Beatles.`), one row per group with the variants and their files; and "can't be identified
  reliably" (a `meta:` key, V2-D32). Each issue has a stable `kind` identifier, a `subject` (the
  album ref, or for a library-wide group its normalised name), the files (track refs, in album
  order) and, for inconsistencies, the values with their counts. A 20,000-track index finishes in
  well under a second: measure it in a test with a generated index and state the number.
- **One-click fixes** where the answer is clear, as the exact change T38's job takes (`[{ref,
  change}]`, the same `TagChange` DTO; `meta:` files are left out and the fix says how many):
  *Use the most common value* for an inconsistency with one clear mode (a tie offers none);
  *Set album artist to "…"* when one artist is on more than half the album's tracks; *Number in
  order* for missing or duplicate track numbers (the order: disc, then existing number, then file
  name; say if you choose otherwise); *Use the most common spelling* for a near-duplicate album
  title or album artist (single-valued fields only; track artists get *Fix…* only); *Use folder
  image* for a missing cover when the folder has one. Everything else has no one-click fix (*Fix…*
  in T40 opens the editor). The fix is computed with the issue, shown first by T40, and applied
  through `api.localTagsWrite` unchanged; T39 does not write files.
- **Ignores** in `library.db`: a `tag_health_ignores (subject, kind, created_at)` table (primary
  key `subject, kind`) through the schema's migration path (version bump, the existing
  pre-migration backup), so ignores are backed up and restored with the library. Removing Local
  with *also delete its data* deletes them, like its favorites.
- **Commands** (async, blocking work off tokio workers, all `NOT_EXPOSED`):
  `local_tag_health() -> TagHealthDto { issues, ignored, count, computed_at }` (ignored issues
  listed separately, `count` = the shown ones), `local_tag_health_ignore(subject, kind)`,
  `local_tag_health_unignore(subject, kind)`. Results are cached in the app and **recomputed after
  each scan that changed something and after each tag job or restore** (one recompute when several
  arrive together), then a `local_tag_health_changed { count }` event. With Local off or not set
  up, the answer is empty and the count 0. No tag value is logged.
- **api.ts:** the DTO mirrors and `api.localTagHealth`, `api.localTagHealthIgnore`,
  `api.localTagHealthUnignore`, plus the event name, so T40 only builds UI.

### Tests

Each check on a fixture index (built with the index's test helpers, no audio files needed where
the index suffices): a clean album has none; each issue kind found with the right files and
values; near-duplicate grouping (case, spaces, trailing punctuation; `AC/DC` and `ACDC` are not
near-duplicates); `meta:` files reported and left out of fixes; each one-click fix's exact change,
and no fix for a tie or an unclear album artist; the 20,000-track timing; the migration (an old
`library.db` gains the table, the backup is taken); ignore/unignore round trip and `count`; the
removal hook; the recompute after a scan and after a job (one event for a burst); the remote
classification test.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's test and clippy with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`.

---

## T36 — M3U8 import and export (app + ui)

**Scope:** `crates/oxitide-app/` (a `library/m3u8.rs` module for parsing and writing, the two
commands, the `m3u8-import` backup reason in `library/backup.rs`, `remote/rpc.rs` `NOT_EXPOSED`),
`oxitide-local` only for a lookup it lacks (a path → location, an audio key → track), `ui/` (the
import button, the export menu item, the import report, `api.ts`), locales (`app`, notes, machine
drafts), `ui/design/`, `docs/agents/app-shell.md`. Not T39's files (tag health runs in parallel:
`oxitide-local/src/health/`, the `tag_health_ignores` migration in `library/schema.rs`). Spec:
V2-D22, V2-D21, V2-D31 (backups), V2-D23.

**Read first:** "As landed (T34)" and "(T35)" in this plan (the playlist commands, the store,
where the buttons go); `library/playlists.rs` (create with items, the snapshot `QueueItem`s) and
`library/backup.rs` (the backup sets, the plain-thread rule); `commands.rs`'s `local_track_file`
(how a local ref resolves to its primary copy's path) and `local_add_folder` (the native dialog
from Rust; no capability grants the webview a dialog); `oxitide-local`'s index reads and
`audio_key.rs`.

### What to build

- **Export** `oxitide_playlist_export(id) -> Option<ExportReportDto>`: a native *Save as* dialog
  from Rust (default name: the playlist's name made safe for a file name, `.m3u8`), then the file
  written as UTF-8 without a BOM, atomically (a temp file beside it, then a rename): `#EXTM3U`,
  `#PLAYLIST:<name>`, and per entry `#EXTINF:<secs>,<artist> - <title>` followed by the local
  entry's absolute path (its primary copy, resolved like `local_track_file`), or for any other entry
  (TIDAL, a local track whose drive is away or that no longer resolves) a `# ` comment line naming
  the snapshot's artist and title and why it has no path. The report: entries written as paths,
  as comments, and the file's name (not its full path). `None` when the dialog is cancelled.
- **Import** `oxitide_playlist_import() -> Option<ImportReportDto>`: a native *Open* dialog
  (`.m3u8`, `.m3u`), the file read (bounded: refuse over 10 MB or 20,000 entries; UTF-8 with a BOM
  stripped, invalid bytes replaced), comments and `#EXT…` lines skipped except `#PLAYLIST:` (the
  name; else the file's stem) and `#EXTINF` (kept as the miss's label), relative paths resolved
  against the playlist file's folder, `file://` URLs decoded, `http(s)` lines counted as misses.
  Each path resolves to a local track ref **by location first** (the path inside an indexed root),
  **then by audio key** (the file's key, when it exists and is a supported type, matched to an
  indexed track: a moved file is still found). Before anything is created, an `m3u8-import` backup
  set is taken on a plain thread (a refused backup creates nothing and says so). Then one
  `oxitide_playlist_create(name, "", items)` with the snapshots built the way the queue builds
  local items, the `oxitide_playlists_changed` event, and the report: the new playlist, how many
  were added, and the misses (line number and its label or path) — the misses are shown to the
  user, never logged.
- **UI:** *Import playlist…* in the sidebar's OxiTide playlists head (beside `+`; in rail mode in its
  menu); *Export as M3U8…* in the playlist page's *More* menu. After an import the store gets the
  playlist (`oxitidePlaylists.apply`) and the page opens; when there were misses, a report dialog
  lists them (the first 200, then a count), with a *Copy list* button. Export ends in a toast
  naming the file and saying how many entries became comments. Errors are toasts with the
  backend's message.
- **i18n and design:** every string through `t()` with notes, machine drafts for the shipped
  languages using the glossary, the warning count must not rise (219 today); the report dialog in
  `ui/design/`.

### Tests

Rust: export of a mixed playlist (local paths, a TIDAL entry and an unresolved local entry as
comments, `#EXTINF` lines, no BOM, the temp file gone); a name with characters a file name cannot
hold; import of relative, absolute and `file://` paths, a BOM, Windows line endings, `#PLAYLIST`,
an `http` line, a missing file, a file moved outside its indexed path found by its audio key; the
10 MB / 20,000-entry bounds; the backup taken first and a refused backup creating nothing; the
remote classification test. Dialogs are injected (as `local_add_folder`'s picker is) so tests run
without a window. UI: the import button and the report dialog (misses, the 200 cap, *Copy list*),
the export menu item and its toast, the store updated and the page opened after an import.

### Gates

`cargo metadata --locked`, `cargo fmt --all -- --check`, `cargo test --workspace --no-fail-fast`,
`cargo clippy --workspace --all-targets -- -D warnings` (and the app crate's test and clippy with
`--features release-identity`), `npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix
ui run build`, `node scripts/i18n/check.mjs` (no new warnings), `node --test
scripts/i18n/i18n.test.mjs`.

---

## T40 — the tag health page (ui)

**Scope:** `ui/` only: a `local-tag-health` route (`lib/nav.svelte.ts`, `RoutedPage.svelte`,
`lib/titles.ts`), `views/LocalTagHealth.svelte` and its components, a `lib/tagHealth.svelte.ts`
store, the Local sidebar group's *Tag health* entry with its count (`Sidebar.svelte`), the count on
Local's card in Settings → Sources (`components/settings/LocalSourceBody.svelte`), locales (`app`,
notes, machine drafts), `ui/design/`, `docs/agents/ui.md`. **No Rust**: T39's commands and T38's
job are the whole backend; their "As landed" notes in this plan's header are the contract. Spec:
V2-D40, V2-D39, V2-D41 (the Local group).

**Read first:** "As landed (T39)" (the DTO, the kinds, the fix shape, the event, which fields are
tag values) and "As landed (T38)" (`tagEditor.open(refs, {prefill})`, `api.localTagsWrite`, its
progress event and report codes, `tagEditor.onSaved`); the Local group in `Sidebar.svelte` and
`views/LocalAlbums.svelte` / `LocalTracks.svelte` for the page style; `lib/dialogs.svelte.ts` /
`ConfirmDialog`.

### What to build

- **Store** `lib/tagHealth.svelte.ts` (injected deps, started once at boot like the source and
  playlist stores): the report from `api.localTagHealth()`, refreshed on
  `local_tag_health_changed`; `count` read by the sidebar and the Settings card without loading
  the page. Empty and 0 when Local is off.
- **Page** *Tag health*, reached from the Local group's entry (it shows the count; hidden with
  Local off, like the group's other entries): issues grouped by kind (a heading per kind with its
  count, every kind's name and one-line explanation through `t()`), each row showing the album (or
  the issue's label) and its file count, expandable to the files and, for inconsistencies, the
  values with their counts. Actions per row: *Fix…* (opens the editor through
  `tagEditor.open(issue.files, { prefill })`, with a `prefill` built from the issue: the fix's
  change when there is one, else the field the issue is about left for the user), the one-click
  fix when `fix` is present, and *Ignore*. An "Ignored" section (collapsed) lists the ignored
  issues with *Undo*. A large list stays smooth (virtualise or page it like the Local lists:
  thousands of rows on a messy library); width-driven layout in CSS only.
- **One-click fix:** shows the exact change first, in a dialog: the field, the new value, and the
  files it touches (by title), with the `skipped_meta` count when files are left out; on confirm
  `api.localTagsWrite(job, fix.edits)` unchanged, the progress (`local_tags_progress`) and then the
  report in the dialog with T38's codes as words (reuse T38's code → message mapping, do not
  duplicate it); the page refreshes from the event the backend sends after its recompute, plus the
  Local views through the same refresh T38's modal triggers. Busy (another job) is a message, not
  a failure.
- **Empty states:** Local off / not set up; never scanned; no issues ("Your tags look good"); a
  load error with *Retry*.
- **i18n and design:** every string through `t()` with notes; **subjects, labels and values are tag
  values**: shown as text, never put into a message key or logged; machine drafts for the shipped
  languages using the glossary; the warning count must not rise (219 today); the page and the fix
  dialog per mode in `ui/design/`.

### Tests

The store (load, the event, count 0 with Local off); the sidebar entry's count and the Settings
card's; the page (grouped kinds, a row's files and values, *Fix…* calling `tagEditor.open` with
the expected prefill per fix kind and for a kind without a fix, *Ignore* / *Undo*); the one-click
fix dialog (the change shown, `skipped_meta`, `localTagsWrite` called with `fix.edits` unchanged,
progress, a report with a failure code, `busy`); the empty states; the route and its title.

### Gates

`npm --prefix ui run check`, `npm --prefix ui test`, `npm --prefix ui run build`, `node
scripts/i18n/check.mjs` (no new warnings), `node --test scripts/i18n/i18n.test.mjs`.

---

## Wave 2–4 outlines

- **T35 ui — OxiTide playlists:** written in full below ("T35").
- **T36 app + ui — M3U8 (V2-D22):** written in full above ("T36").
- **T38 app + ui — tag editor (V2-D39):** written in full above ("T38").
- **T39 local + app — tag health (V2-D40):** written in full above ("T39").
- **T40 ui — tag health page:** written in full above ("T40").
- **T41 app + ui — Local integrations (V2-D13):** written in full above ("T41").
