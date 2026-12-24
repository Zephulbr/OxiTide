# V2 M7: the release build's first run (preview adoption and 1.x migration)

- **Date:** 2026-11-29
- **Status:** M7-D1 to M7-D7 agreed with the owner as proposed (2026-11-29). T59, T61 and T60 merged the same
  day (`55c0cf06`, `75e492f3`, `21522146`); the first run is complete in code, not yet smoked on a real machine or
  gated on Linux. The rest of M7 (the parity gate V2-D5, the perf runs, the smokes, the 2.0 release
  identity switch-over) is the owner's or comes after M6b, and is planned separately: since 2026-12-23 in
  the release gate, `notes/2026-12-23-v2.0.0-release.md`.
- **Spec:** `docs/superpowers/specs/2026-10-17-oxitide-v2-modular-sources-design.md`, V2-D4 ("Preview →
  release carry-over", agreed 2026-10-17), V2-D16 (migration), §7 ("carry-over", "legacy reads"), the
  durability rules (backups before the carry-over and migration). The 1.0 gate's persisted-data versioning
  step is done (`plans/notes/2026-10-17-v1-release-gate.md`); V2 already reads every 1.x file tolerantly.
- **Run as:** `2026-11-12-v2-m0-m1-foundations.md`, "How this plan is run": each task in its own worktree,
  briefed to reset to its base commit, reviewed and merged by the session. Two agents at a time.

## What the code already says

- The release identity's data root **is the 1.x root** (`identity.rs`: `PROJECT_DIRS_NAME` is `OxiTide` in a
  release build; Windows `%APPDATA%\OxiTide`, Linux `~/.config/oxitide`). The 2.0 installer replaces 1.x (same
  identifier), so 1.x and 2.0 never run at once.
- A preview build copied the 1.x files into its own root on its first run (`import.rs`) and wrote
  `import.json`, whose `imported_at` is the point after which 1.x's own writes are newer.
- The preview import **reset** settings that would collide with a running 1.x: the audio cache folder, the
  phone remote (off, preview port), hotkeys, Last.fm / ListenBrainz, Discord, the output device, exclusive
  mode and every per-device mode.

## Decisions (agreed with the owner, 2026-11-29)

- **M7-D1 — A full backup comes first, and nothing is deleted.** V2-D4 says "the 1.x root is left
  untouched", but the release build lives in that root, so its files must change. Instead, before anything
  else, the first run copies the whole 1.x config folder (everything except the audio cache) to
  `config.v1-backup-<YYYY-MM-DD>` beside it, with a `manifest.json` of each file's size and SHA-256, checked
  after the copy. If the copy cannot be completed and checked, nothing else runs (the app starts on the 1.x
  files as they are, read tolerantly, and tries again next start). The backup is never deleted by the app.
- **M7-D2 — With a preview root: the preview's data, plus what 1.x wrote since.** As V2-D4: the preview's
  files become the release root's, then 1.x's history records newer than `imported_at` are merged in (sorted
  by time, de-duplicated by track and start time) and track flags are unioned.
- **M7-D3 — The settings the preview reset come back from 1.x.** "Settings come from the preview" would lose
  your 1.x hotkeys, scrobbling, Discord, phone remote, output device and exclusive mode, which the preview
  only turned off to avoid fighting 1.x. Each of those fields takes 1.x's value **when the preview still has
  the value the import set** (you never changed it in the preview); a field you did change in the preview
  keeps the preview's value. Every other setting comes from the preview.
- **M7-D4 — The queue you used last wins.** `session.json` (and `session.parked.json`) come from whichever
  root wrote it most recently.
- **M7-D5 — What stays 1.x's, what comes from the preview.**
  - Kept from 1.x (the preview never had them, or its copies only work for the preview): paired phones
    (`remote.json`; a phone paired to the preview used the preview's port), `tidal_session.json`, the
    pending-scrobble queue, the `tidal://` scheme backup, the audio cache, and the TIDAL login (the release
    keyring entry, untouched).
  - From the preview (V2-only data): `library.db` (OxiTide playlists, local favorites) and its `backups/`
    sets, `local.db` (rebuildable, copied to save a rescan), the analysis store, mixes' state, the Connect
    files (`cast_devices.json`), and the JSON caches.
  - Learned device capabilities (`device_caps.json`): the union, newest entry per device.
- **M7-D6 — The preview root is left as it is.** The preview build may still be installed and keeps working
  from its own root; the notice (M7-D7) says the preview folder can be removed once you are happy. The
  preview's keyring entry is not touched.
- **M7-D7 — One notice after the first run.** A dismissable notice says what happened: "Your OxiTide data
  was moved to 2.0. A copy of the 1.x data is in <folder>." With adoption, also "Settings come from OxiTide
  Preview; 1.x setting changes made after <date> were not carried over." On a failure, it says the app is
  running on the 1.x data and will try again. *Changed 2026-12-23 (owner): plainer words, no folder path (the
  copy is in Settings → Storage, BK-D14), and good news goes away by itself after 8 seconds (DESIGN §2.8).*
- **Without a preview root (V2-D16):** after the backup, each 1.x file is read by its module's own tolerant
  reader and written back by its V2 writer, so every saved id becomes a ref (`123` → `tidal:123`) and every
  file carries its version. No separate rewriting code: the readers are the ones the "legacy reads" fixtures
  already test. A file that does not read is left as it is (its module already handles that at runtime) and
  listed in the notice.
- **Run once:** `migration.json` in the release root records the outcome (`adopted` / `migrated` / `fresh`),
  the backup folder, the files touched and skipped, and the time. Its presence means nothing runs again. A
  fresh install with no 1.x files writes it with `fresh` and does nothing else.

## Tasks

| Task | Area | What | Depends on |
|---|---|---|---|
| T59 | app | The first-run frame: detection, the `config.v1-backup-<date>` copy and its check, the in-place migration through the modules' readers and writers, `migration.json`, the startup hook, crash safety | decisions agreed |
| T60 | app | Preview adoption on T59's frame: the file plan of M7-D2 to M7-D6, the history merge, the flags and capabilities unions, the settings rule of M7-D3 | T59 |
| T61 | ui | The one-time notice (M7-D7) from `get_migration_notice` / `dismiss_migration_notice` | T59's command shapes |

T59 and T61 in parallel against the notice's shapes below; T60 after T59.

### The notice's shapes (T59 builds, T61 consumes)

| Command | Kind | Returns | Remote |
|---|---|---|---|
| `get_migration_notice` | async | `MigrationNoticeDto \| null` | `NOT_EXPOSED` |
| `dismiss_migration_notice` | sync (writes `migration.json`) | `()` | `NOT_EXPOSED` |

`MigrationNoticeDto { outcome: "adopted" | "migrated" | "failed", backup_dir: Option<String>, since:
Option<String>, skipped: Vec<String> }` (serde's snake_case). `null` when there is nothing to say: a fresh
install, no first run yet, or a notice already dismissed. `backup_dir` is the full path of
`config.v1-backup-<date>` (absent only when `failed` happened before the backup completed); `since` is the
preview's `imported_at` (RFC 3339 UTC), present only for `adopted`; `skipped` lists files left as they were,
relative to the data root with `/`. A `failed` notice is not stored as dismissed for good: the next start
tries again and may replace it.

## T59 — the first-run frame and the in-place migration (oxitide-app)

Read first: `AGENTS.md`; `docs/agents/app-shell.md` ("Preview identity", the state files, the library's
backup sets); the spec's V2-D4, V2-D16, §7; this plan's decisions; `import.rs` (its atomic writes, the
1.x/preview layout helpers, `run_at_startup` and when it runs), `identity.rs`, `config.rs` (the roots),
`session.rs`, `history.rs`, `track_flags.rs`, the caches; and `git show release/1.x:<file>` for every file
1.x writes (the inventory must come from 1.x's code, not from memory).

### What to build

- **`migrate.rs`** with a pure entry point over paths and a clock, like `import_if_needed`:
  `run_if_needed(root, preview_root: Option<&Path>, now) -> Result<Option<MigrationReport>, String>`, and
  `run_at_startup()` that calls it only in the release identity (`!IMPORTS_RELEASE_DATA`), before anything
  reads `config.toml`, never blocking startup on a failure.
- **Detection:** `migration.json` present → nothing. No 1.x file in `root` (the inventory) → write `fresh`.
  Otherwise migrate (T59) or adopt (T60; T59 leaves a clear seam and treats a preview root as "not yet
  handled": it migrates in place and says so in the report, until T60 lands).
- **Backup (M7-D1):** copy the config folder except the audio cache to `config.v1-backup-<date>` (a second
  run the same day after a failure reuses a complete backup, or writes `-2`, never overwrites); manifest with
  sizes and SHA-256, re-read and compared after the copy; built in `<name>.partial` and renamed when complete.
- **In-place migration:** every later step reads **from the backup** and writes into the root, so a crash at
  any point re-runs to the same result. Each module's tolerant reader, then its V2 writer, through `.tmp` and a
  rename. A file that does not read is left and recorded. `migration.json` is written last.
- **The notice's data:** the two commands exactly as "The notice's shapes" above, in `generate_handler!`,
  `SYNC_COMMANDS` for the sync one, `NOT_EXPOSED`; the dismissal stored in `migration.json`. A failure that
  stopped the run is kept where the command can report it (not in `migration.json`, whose presence means
  done).

### Tests

All on temporary roots built from fixture files shaped like real 1.x files (the "legacy reads" fixtures where
they exist; no real ids or tokens): fresh install; a full 1.x root migrated (every file V2-shaped afterwards,
ids as refs, versions set, contents otherwise equal); a file that does not read is left and listed; the
backup's manifest matches; a failed backup stops everything and leaves the root byte-identical; a crash
injected after each step re-runs to the same final root; a second run does nothing; the audio cache is not
copied; the preview identity never runs it.

### Gates

`cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`.
No new dependency (`sha2` is already in the workspace).

- **As landed (T59), 2026-11-29:** commit `b525e877` on `v2/t59-first-run-migration` (base `e4a5d962`), merged as
  `55c0cf06`; reviewed in the session (the deletions, the retry rule, the startup gate). On the merge: clippy 0,
  the 19 migrate tests pass in both identities, Linux cross-clippy 0 in both identities (the agent's WSL had no
  toolchain).
  - **Files:** new `migrate.rs` and `migrate/tests.rs`; hooks in `main.rs` (`migrate::run_at_startup()` right after
    `import::run_at_startup()`, before `Config::load`), `commands.rs`, `remote/rpc.rs`; side-effect-free readers and
    writers the runtime now calls too: `Config::parse` / `to_toml`, `session::parse` / `encode`
    (`SessionReadError`), `history::parse_file` / `encode_file` (all or nothing), `track_flags`, `lyrics`,
    `artwork` `parse_file` / `encode_file`; `config::preview_data_root()`, `identity::PREVIEW_PROJECT_DIRS_NAME`;
    `import.rs` helpers made `pub(crate)`; `docs/agents/app-shell.md` "Release first run (V2 M7, T59)".
  - **1.x inventory** (from `release/1.x` at `4f73c6a2`): rewritten in the 2.0 shape `config.toml`,
    `session.json`, `session.parked.json` (version 2, refs), `history.jsonl` (`version: 1`, refs),
    `cache/track_flags.json`, `cache/lyrics.json` (`tidal:<n>` keys), `cache/palettes.json` (`<room>|tidal:<uuid>`);
    kept as they are (2.0 reads them unchanged) `device_caps.json`, `remote.json`, `tidal_session.json`,
    `cache/album_dates.json`, `tidal-scheme.reg`, the modules' `.bak` files; not copied: the audio cache and logs;
    the keyring untouched. The pending-scrobble queue is memory-only in 1.x, so there is nothing to carry.
  - **API:** `run_if_needed(root, preview_root, now) -> Result<Option<MigrationReport>, MigrationError { message,
    backup_dir }>`, `run_at_startup()`, `notice()`, `dismiss_notice(now)`; commands exactly as the shapes table
    (`Option` fields go out as `null`, matching T61).
  - **`migration.json`:** `{version: 1, outcome: "migrated" | "fresh" | "adopted", at, app_version, backup_dir,
    since, preview_root, files, kept, skipped: [{file, reason}], dismissed_at}`; reasons are fixed text that never
    quotes a file. Present means done, even when it does not read. **Backup:** `config.v1-backup-<UTC date>[-n]/`
    with `manifest.json` `{version: 1, created_at, app_version, from, files: [{path, size, sha256}], excluded}`.
  - **Crash safety:** an OS lock (`migration.lock`) for the run; the backup built in `.partial`, every copy synced
    and read back against the manifest, then renamed; the migration reads only the backup (hashed again before
    use) and writes through `<name>.migrate.tmp`, fsync, rename; `migration.json` last. The only deletions are the
    run's own `.partial` folders and `.migrate.tmp` files.
  - **Against the brief, accepted in review:**
    1. **A backup is reused only while the root still matches it** (same bytes, or the same data through the
       module's reader); otherwise a new `-2` backup is taken from the current root. As written ("reuse the same
       day"), a retry after a failed run would have undone what the app wrote since: plays, the queue, settings.
    2. `MigrationError` carries `backup_dir`, so a `failed` notice can name a completed backup.
    3. On Linux the backup sits inside the config folder (which is the data root there) and is left out of its
       own copy; the date in the name is UTC, as the library's backup sets are (kept).
    4. Also left out of the backup: `cache/art/` and the run's own files.
    5. `config.toml`, `lyrics.json` and `device_caps.json` get no version field (their 2.0 writers write none).
    6. History is all or nothing: one unreadable line leaves the file as it was, listed in `skipped`.
    7. The rewritten `config.toml` carries every 2.0 default (1.x comments survive only in the backup); palette
       entries whose art id does not read are dropped (they remain in the backup).
    8. Windows renames retry up to five times on access-denied or sharing violations.
    9. No `library.db` pre-operation set: 1.x has no library; the 1.x backup covers everything.
  - **Seam for T60:** a preview root (found by its `import.json`) is recorded in `migration.json` and never written;
    adoption replaces the in-place step at the two `T60:` comments in `run_with`.
  - **Must not ship alone:** with T59 only, a release build on a machine with a preview root would migrate in place
    and never adopt (the marker says done). No release build is made from this branch before T60 lands.
  - **Tests:** 16 (19 counting helpers) on temporary roots, including a crash after every step, a root changed after
    a failure, a damaged backup, a held lock and the preview identity never running it. Gates fmt 0, `cargo test
    --workspace` 0, clippy 0, plus `--features release-identity` clippy and tests.

## T61 — the one-time notice (ui)

Read first: `AGENTS.md`; `docs/agents/ui.md`; M7-D7 and "The notice's shapes" above; how the app already shows
a startup warning that stays until dismissed (the library's degraded-library warning is one) and how it shows
a local path or opens a folder, if it does.

### What to build

- `api.ts`: `MigrationNoticeDto` and the two wrappers, exactly as the shapes table.
- At startup, once, `get_migration_notice`; when it is not `null`, a dismissable notice in the app's existing
  style for startup warnings (not a toast that vanishes on its own):
  - `migrated`: "Your OxiTide data now uses 2.0. A copy of the 1.x data is in {folder}."
  - `adopted`: "OxiTide 2.0 took over your OxiTide Preview data. A copy of the 1.x data is in {folder}.
    Settings come from the preview; changes made in 1.x after {date} were not carried over. You can remove the
    preview's folder once you are happy." `{date}` through `Intl` with `i18n.locale`, date only.
  - `failed`: "OxiTide couldn't finish moving your data to 2.0 and is using the 1.x data as it was. It will try
    again next time it starts." With `backup_dir`, also where the copy is.
  - `skipped` not empty: one more line, "These files were left as they were: {files}."
  - If the app can open a folder already, an *Open folder* action for `backup_dir`; otherwise the path as
    selectable text.
  - *Dismiss* calls `dismiss_migration_notice` and hides it.
- Text through `t()` in `app.json` with translator notes, machine drafts for the shipped languages as T58 did
  (the i18n gate needs them); semantic tokens only; `ui/design/DESIGN.md` if the notice adds anything visual.

### Tests and gates

jsdom against a mocked `invoke`: nothing shown for `null`; each outcome's text; the `since` date formatted;
`skipped` listed; *Dismiss* calls the command and hides the notice; asked once per start. Gates:
`npm --prefix ui run check`, `npm --prefix ui test`, `node scripts/i18n/check.mjs`.

- **As landed (T61), 2026-11-29:** commits `8735e5a5` (UI) and `e03ead69` (machine drafts, 23 languages) on
  `v2/t61-migration-notice` (base `e4a5d962`), merged as `75e492f3` after T59; reviewed in the session. On the
  merge: svelte-check 0, `NoticeArea.test.ts` 23 passed.
  - **Files:** new `ui/src/lib/migrationNotice.svelte.ts` (`migrationView`, `formatMigrationDate` with
    `dateStyle: "medium"`, `joinFileNames` with `Intl.ListFormat`, `createMigrationNotice`, the app's
    `migrationNotice` store); `api.ts` (`MigrationNoticeDto` with `backup_dir` / `since` as `string | null`, matching
    T59's `null`s; `getMigrationNotice`, `dismissMigrationNotice`); `NoticeArea.svelte` and its test; `app.json`,
    notes, drafts; `ui/design/DESIGN.md` §2.8; `docs/agents/ui.md` (added at merge).
  - **Where:** the notice area's first row, so it is hidden in mini, onboarding and the login like the others;
    `migrated` / `adopted` in the info tone (`role="status"`), `failed` as a warning (`role="alert"`). The backup
    path is a selectable `<code class="path">` block (Settings' cache-folder style).
  - **Keys:** `notices.migrated`, `notices.adopted` (`{date}`), `notices.adoptedUndated`, `notices.migrationFailed`,
    `notices.migrationCopy`, `notices.migrationSkipped` (`{files}`).
  - **Against the brief, accepted in review:** no *Open folder* (the app has no command that opens an arbitrary
    folder; a small follow-up if wanted); the folder sentence is its own line shared by every outcome, so a missing
    `backup_dir` never leaves an empty placeholder; `adoptedUndated` when `since` is missing or does not parse; the
    area now also shows when only an action error remains (a failed dismissal was silent before).
  - **Tests:** 11 jsdom against a mocked `invoke`; gates svelte-check 0, `npm --prefix ui test` 0 (2436), i18n 0.

## T60 — preview adoption (oxitide-app)

Read first: `AGENTS.md`; `docs/agents/app-shell.md` ("Preview identity", "Release first run (V2 M7, T59)", the
library and its backup sets); decisions M7-D2 to M7-D7 above; T59's "As landed" note; `migrate.rs` (the two
`T60:` seams, the backup and its manifest, `write_atomic` and the lock), `import.rs` (`reset_imported_settings`:
exactly which fields the preview import set, and to what), `identity.rs`, `history.rs`, `track_flags.rs`,
`device_caps.rs`, `library/backup.rs` (`VACUUM INTO` and `quick_check`), `sources/local.rs` (`local.db`).

### What to build

At the seams, with a preview root that has `import.json`: **adopt** instead of migrating in place. The 1.x side is
read from T59's backup, the preview side from the preview root, which is **only read, never written** (the
preview build may be running at the same time, as a separate app). Everything lands in the release root through
T59's atomic writes, and `migration.json` (`outcome: "adopted"`, `since` = the preview's `imported_at`) is last.

- **Settings (M7-D3):** start from the preview's `config.toml`. For each field `reset_imported_settings` sets
  (the audio cache folder, `[remote] enabled` and `port`, `[hotkeys]`, Last.fm and ListenBrainz enabled, Discord,
  the output device, exclusive mode, each device's mode), take 1.x's value when the preview's still equals what
  the import set; otherwise keep the preview's. Compare against the **preview identity's** values (its remote
  port), not the release build's, and per device for the modes. A preview `config.toml` that does not parse falls
  back to 1.x's (migrated as T59 does), listed in `skipped`.
- **Queue (M7-D4):** `session.json` and `session.parked.json` each from whichever side wrote it last. 1.x's time is
  the original file's modification time, not the backup copy's: record it in the backup manifest (a `mtime` field;
  older manifests without it count as "1.x is older") so a re-run after a crash decides the same way.
- **History (M7-D2):** the preview's records plus 1.x's records that started after `imported_at`, de-duplicated by
  track ref and start time, in time order; complete lines only from the preview (it may be appending). Both sides
  read through `history::parse_file`; a side that does not read is kept as it is and listed (never half-merged).
- **Unions:** track flags (both sides); `device_caps.json` per device, the newer entry; the JSON caches (lyrics,
  palettes, album dates) the preview's, plus 1.x's entries it lacks.
- **Kept from 1.x (M7-D5):** `remote.json`, `tidal_session.json`, `tidal-scheme.reg`, the audio cache (through the
  settings rule above), the keyring. **From the preview:** `library.db` and `local.db` copied **through SQLite**
  (`VACUUM INTO`, then `quick_check`, as `library/backup.rs` does; never a raw copy, since the preview may be
  running), the library's `backups/` sets (complete sets only), `cast_devices.json`, and any other V2-only state
  file the preview root holds (list them from the code; leave out `import.json`, `cast.json`, logs and the audio
  cache).
- **The preview root and keyring (M7-D6):** untouched.
- **A failure** at any step leaves what T59 leaves (the 1.x files, migrated or as they were, never half-adopted)
  and a `failed` notice; the next start retries. A `failed` notice after a caught panic keeps `backup_dir` when the
  backup had completed (T59's open point).

### Tests

On temporary roots only, with preview roots shaped like a real preview (an `import.json`, V2 files, a
`library.db` and `local.db` with rows): adoption end to end; each M7-D3 field taken from 1.x when unchanged in the
preview and kept when changed, the remote port compared with the preview's default, per-device modes; the
session from the newer side, decided the same way on a re-run; history merged without duplicates and in order,
with records before `imported_at` from 1.x left out; flags and capabilities unions; the SQLite copies pass
`quick_check` and hold the rows, including while the source is open by another connection; the preview root
byte-identical afterwards; a crash after every step re-runs to the same root; a preview `config.toml` that does
not parse; a preview root without `import.json` is not adopted. Gates as T59, plus `--features release-identity`
clippy and the migrate tests.

- **As landed (T60), 2026-11-29:** commits `bcb81625` (code) and `affe272d` (`app-shell.md`) on
  `v2/t60-preview-adoption-2` (base `1151fa10`; rebuilt from the WIP `879fa659` of a run stopped at the usage limit,
  which is not in the history), merged as `21522146`; reviewed in the session (the apply/undo, the SQLite copies,
  the detection order, the panic recovery). On the merge: fmt 0, `cargo test --workspace` 0 (oxitide-app 1163), both
  clippy runs 0, the 40 release-identity migrate tests green three times. Linux gates not run (no cross sysroot, and
  WSL has no Rust toolchain).
  - **Files:** new `migrate/adopt.rs` and `migrate/adopt/tests.rs`; `migrate.rs` (detection, `startup_with`,
    `recover_after_panic`, the manifest's `mtime`, `ADOPTION_READS` in the backup-reuse check); path-free readers,
    writers and unions in `track_flags`, `device_caps`, `lyrics`, `artwork`, `album_dates`; `import.rs`
    (`parse_rfc3339_utc`); `library` (`is_set_name`, `check_set_folder`, `DEGRADED_MARKER_FILE`, `backup::read_set`);
    `docs/agents/app-shell.md` "Preview adoption (V2 M7, T60)", which holds the full file plan.
  - **Detection:** a preview root with `import.json` is adopted; without it, migrated in place (`preview_root`
    recorded); an `import.json` that does not read stops the run (`failed`, nothing changed). A committed journal is
    resumed before the preview is read at all.
  - **File plan:** `config.toml` the preview's with M7-D3; the sessions from the side written last (preview mtime
    against the manifest's original 1.x `mtime`; a tie or a manifest without it goes to the preview); history the
    preview's complete lines plus 1.x's from `imported_at` on, de-duplicated, stably sorted; unions for track flags,
    device capabilities and the three JSON caches; from the preview `library.db` (with its degraded marker only),
    `local.db`, `cast_devices.json` and each complete backup set under a name the root lacks; 1.x's `remote.json`,
    `tidal_session.json`, `tidal-scheme.reg`, `.bak` files, audio cache and keyring untouched.
  - **SQLite copies:** a closed source through an `immutable=1` URI (re-copied if size, mtime or companions change);
    an open one (`-wal` + `-shm`) through a plain read-only connection; any other state retried, then the run fails.
    Each copy is `journal_mode=DELETE`, passes `quick_check`, is synced and has nothing beside it; a damaged source is
    listed as "did not pass its check".
  - **Formats:** manifest entries gain optional `mtime` (Unix ms; version stays 1); `migration.json` unchanged
    (`adopted`, `since`, `preview_root`, `files` the targets, `kept` without merged files); new journal
    `migration.adopt/plan.json` `{version: 1, created_at, backup_dir, marker, entries: [{target, kind:
    file|database|folder, sha256, replaces?, aside}]}`.
  - **Crash safety:** stage in `migration.adopt.partial/` (root untouched; a stale staging removed under the lock),
    commit by renaming it `migration.adopt`, apply by renames: a target equal to the backup's copy is replaced,
    anything else moved to `<target>.replaced-<stamp>[-n]` and kept; no rename lands on an existing name;
    `migration.json` last, then the journal removed. A crash after the commit finishes the same plan without the
    preview; a failure or panic while applying undoes every step from what is on disk; an undo that cannot finish
    keeps the journal. The only deletions are the run's own staging, journal and temp files. This closes T59's
    "must not ship alone".
  - **Against the brief, accepted in review:**
    1. `device_caps.json` takes both records for a device widened together, not "the newer entry": records carry no
       time and only grow, as the store itself does.
    2. An `import.json` that does not read stops the run instead of migrating in place (`migrated` would strand the
       preview's data for good).
    3. A preview with no 1.x files beside it is adopted with no backup (`backup_dir: null`; T61 handles it).
    4. 1.x history is merged from `started_at >= imported_at`, not strictly after; de-duplication covers the overlap.
    5. Skipped preview files are named from the folder both roots sit in (`OxiTide Preview/config/config.toml`); a
       replaced 1.x file that did not read is listed by its backup path, which holds the only copy.
    6. A 1.x config with the old global `exclusive = true` gets its selected device back as exclusive (the import
       cleared the switch before `Config::parse` could move it onto the device).
    7. No library pre-operation set: an existing `library.db` is always moved aside, never overwritten.
    8. A live preview database is read through its `-shm` (SQLite's shared read lock, as the preview's own readers
       take it): the only way to read un-checkpointed `-wal` rows without a raw copy. The database and `-wal` are
       never written, and a read-only connection never checkpoints.
  - **Open:** a source with odd companions (a `-wal` without `-shm`, a hot `-journal`) fails the run on every start
    until the preview has opened and closed it once (safe; revisit if it shows up). Linux gates on the next CI or
    WSL run.
  - **Tests:** 22 in `adopt/tests.rs` (the migrate filter finds 41, 40 in the release identity): end to end with the
    preview root byte-identical afterwards, the settings rule field by field, the queue decision and its re-run,
    the history merge, unreadable sides, open and damaged databases, files moved aside, a crash after every step, a
    committed plan finished without the preview, failure and panic undone, journal cleanup, URIs. Mutation checks
    confirmed the key tests fail with the draft's bugs put back.
