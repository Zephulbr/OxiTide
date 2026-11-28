# V2 M7: the release build's first run (preview adoption and 1.x migration)

- **Date:** 2026-11-29
- **Status:** Draft for the owner's review: the proposed decisions M7-D1 to M7-D7 below. No task starts
  until they are agreed. The rest of M7 (the parity gate V2-D5, the perf runs, the smokes, the 2.0 release
  identity switch-over) is the owner's or comes after M6b, and is planned separately.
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

## Proposed decisions (owner)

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
  running on the 1.x data and will try again.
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

T59 first; T60 and T61 in parallel after it.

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
- **The notice's data:** `get_migration_notice() -> Option<MigrationNoticeDto { outcome, backup_dir, since:
  Option<String>, skipped: Vec<String>, failed: bool }>` (async) and `dismiss_migration_notice()` (sync), both
  `NOT_EXPOSED`, the dismissal stored in `migration.json`.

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
