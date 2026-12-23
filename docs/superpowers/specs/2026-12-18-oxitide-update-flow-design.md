# OxiTide — Update flow and release notes (2026-12-18)

- **Status:** Approved (owner's go, 2026-12-18) after three prototype rounds; in
  implementation on `feat/update-flow`. Plan: `plans/2026-12-18-update-flow.md`.
- **Owner:** V
- **Scope:** the 1.x desktop app (`release/1.x`, ships as **1.2.0**), merged forward into
  `release/2.x`; the release pipeline (`scripts/release/`, `release.yml`). The phone remote
  is out of scope: every update command stays `NOT_EXPOSED`.

## 1. Problem

- The startup check finds an update and shows a toast that opens Settings. The Settings row
  shows the manifest's `notes`, which has always been the placeholder "OxiTide X.Y.Z":
  `release.yml` calls `make-manifest.mjs` without the notes file. Nobody sees what changed,
  before or after updating, although every release has hand-written notes in
  `docs/release-notes/`.
- The toast disappears, and nothing else says an update is waiting.
- Install is "confirm, then the app closes": there is no "later" between downloading and
  restarting, and nothing brings the music back.
- 2.0 migrates the library, queue and history to a format 1.x cannot read. Users must be able
  to read that **before** they install. The screen shown before an update runs in the
  **installed** version, so it has to ship in 1.x, early enough that most installs have it
  when 2.0 is published.

## 2. Decisions

| # | Decision |
|---|---|
| UF-D1 | **Release.** Ships as 1.2.0 from `release/1.x` (a feature, so a minor; `docs/release.md` allows a 1.x feature release), then merges forward into `release/2.x` so 2.0 has it too. 1.2.0 itself is still offered through the old flow (the installed 1.1.x decides what is shown), so **at least one 1.2.x release follows before 2.0 is published**: it is the first real run of the new review sheet, and it gives installs time to reach 1.2. |
| UF-D2 | **One source for notes:** `docs/release-notes/vX.Y.Z.md`, as today. Its shape: the summary paragraph first, then the disclaimer blockquote, an optional `## Before you update`, then `## New`, `## Improvements`, `## Fixes` (each optional, in that order), then `## Install` and `## Known limits…`. Items are list entries `- **Lead.** text`, optionally with the issue link after the lead: `- **Lead** ([#54](…)). text`. |
| UF-D3 | **Three kinds: New, Improvements, Fixes** (owner). Older files map onto them: `Changes` and `Performance` → Improvements; any other heading (`Languages`, `Accessibility`, `New on Home`, `What's in 1.0`) → New; `Install`, `Known limits…`, `Linux: work in progress` and 1.0's `Performance` (the perf-corpus report) are never shown in the app. A test fails a notes file for 1.2.0 or later that uses any heading other than the three, `Before you update`, `Install` and `Known limits…`. Old files are not rewritten (they match what was published). |
| UF-D4 | **One parser,** in Node: `scripts/release/notes.mjs` turns a file into `{ version, summary, before: [], sections: [{ kind, items: [{ text, issues: [] }] }] }`. Item text keeps a small inline subset (bold, code, links), so a bold lead and a bold phrase inside a sentence both render as written; an issue link in parentheses (`([#54](…))`) moves to `issues` and shows as a chip at the item's end. It is used by `make-manifest.mjs` at release time and by a Vite plugin at build time. Rust never parses Markdown. |
| UF-D5 | **The manifest** (`latest.json`) gains `changelog`: the parsed entries of the newest 15 releases, newest first. Rust reads it from `Update.raw_json` and keeps the entries newer than the installed version, up to the offered one. `notes` stays, now as **plain text** of the newest release, so installs older than 1.2.0 show real text in their Settings row instead of the placeholder. Prereleases never reach a 1.x manifest (they are never Latest). |
| UF-D6 | **Bundled notes.** The UI build embeds every notes file up to the build's own version (`virtual:release-notes`, a plugin in `ui/vite.config.ts` that calls the same parser). It powers What's new after an update and the Release notes list, offline and after a manual install too. Version rows show no date: the bundled files have none, and the owner asked for fewer small labels. |
| UF-D7 | **Discovery.** The startup check is unchanged (10 s after launch, `[updates] check_on_start`). When it finds an update, the toast reads "OxiTide X is available." and its action is **What's new**, which opens the review sheet instead of Settings. A **badge in the caption bar** (owner) stays until the update is installed or skipped: a pill left of the window controls, in four states (available "Update"; downloading, with a progress ring and "NN %"; ready "Restart to update"; scheduled "After this track"). Clicking it opens the review sheet. With the system frame (Linux, `--titlebar-h: 0`), the same states show as a card at the bottom of the sidebar, above Settings. The mini player shows neither. |
| UF-D8 | **Review sheet.** A Modal-based sheet 600 px wide (Modal's default is 560), titled "OxiTide X.Y.Z" with no subtitle (owner: no small eyebrow lines). The body has the Before you update notice when the newest entry has one (the warning `Notice`), then one entry per version since the installed one: the newest open and tagged **New**, older ones folded to their one-line summary, opened on click. The footer depends on the phase: **available**: the note "Music keeps playing while the update downloads. You choose when OxiTide restarts.", Notes on GitHub (release page), Skip this version (quiet), Later, **Update now**. **Downloading**: "Downloading OxiTide X", "a of b MB", a bar, Cancel, **Keep listening** (closes the sheet; the download goes on). **Ready**: "After the restart, OxiTide continues where you left off." (owner's wording), Later, After this track, **Restart now**. The sheet replaces the old install `ConfirmDialog`: opening it and pressing Update now, then Restart now, is the deliberate step. |
| UF-D9 | **Section look** (owner sketch): each kind's name centred between two 1 px rules (`--text` at 20 %); the items hang on a timeline, a 7 px dot per item and a 2 px line between dots with a 5 px gap at each dot. The dot and line take the kind's tone: New `--accent`, Improvements `--text`, Fixes `--success`; the heading stays `--text`. The lead is bold. Issue references show as small chips (`#54`) that open the GitHub issue through `open_external`. |
| UF-D10 | **Download and install are separate.** Update now downloads in the background; the bytes stay in memory in `AppState` until they are installed or the app exits (nothing is written to disk before the installer step). Progress goes out as `update_progress`, as today. Cancel aborts the download. Restart now installs: on Windows `run_exit_work` (the session flush), then the installer in passive mode, which relaunches the app (the plugin's `restart_after_install`, default on); on the Linux AppImage, install and `app.restart()`. |
| UF-D11 | **After this track** (owner: keep). Armed from the ready footer, it fires with the sleep timer's end-of-track timing (≤ 5 s plus the crossfade lead left, shared helper). On fire: the same fade as the sleep timer, the queue moves to the next item, paused at 0 (if there is one), then install as in UF-D10. It is offered only while playing. While armed, the badge reads "After this track" and a toast offers Cancel. Pausing keeps it armed. On the queue's last track it installs when that track ends. |
| UF-D12 | **Continue where you left off.** Before installing, the app writes `config\update_resume.json` (`from`, `to`, `playing`, written-at). On the next start, if the running version is `to`, the file is under 10 minutes old and `playing` was true, playback resumes from the restored session (after After this track: the start of the next track). The file is deleted when read, used or not. |
| UF-D13 | **Skip this version** stores the version in `config\updates.json` (`skipped`). A check that finds that same version shows no toast and no badge. Settings still shows "You skipped X." with Review update. A newer version replaces the skip. |
| UF-D14 | **After an update.** `config\updates.json` also keeps `notes_seen`, the last version whose notes were shown. On start, when the running version is newer: within the same major, a toast "Updated to OxiTide X." with **What's new**; for a new major (2.0), the What's new sheet opens once by itself (owner, 2026-12-18; 2.0 opens its Welcome screen instead, `2026-12-22-oxitide-welcome-2-design.md`). `notes_seen` moves to the running version once the toast or sheet has shown. The sheet lists the bundled entries above `notes_seen` up to the running version, titled "What's new in X.Y.Z" ("Welcome to OxiTide 2.0" for a major), with All release notes and **Got it** in the footer. A fresh install (no config files yet) records the version silently. The first 1.2.0 start after an older version (config present, no `updates.json`) shows the running version only. |
| UF-D15 | **Settings → System → Updates.** Row 1 "OxiTide ‹installed›" has one status line and one action: Check for updates; Review update; Show (while downloading); Restart to update; Don't restart (after-track armed). Row 2 "Release notes", "What changed in this version and the ones before it.", opens the history sheet: the bundled entries, the installed one tagged Installed, and All releases on GitHub. Row 3 is the existing "Check for updates when OxiTide starts". Rows 1–2 are in the settings search index. Installs that can't update themselves (deb/AUR) keep their reason line and still get Release notes. |
| UF-D16 | **Language.** All chrome text goes through `t()` in every shipped language (machine drafts through `apply-draft.mjs`, as for any new string). Release notes stay English, like TIDAL's own text (owner, 2026-12-18). |
| UF-D17 | **Testing hooks** (§5): a Developer card in Settings only in dev builds; `OXITIDE_UPDATE_ENDPOINT` and `OXITIDE_UPDATE_AS_VERSION` honoured only in debug builds; a local manifest server in `scripts/smoke/`; a smoke-only Tauri config overlay for an end-to-end install between two locally signed builds. None of these ship in, or change, a release build. |

## 3. Architecture

### Release pipeline

- `scripts/release/notes.mjs`: `parseNotes(markdown, version)`, `plainText(entry)`,
  `checkHeadings(markdown, version)`. Tests in `release.test.mjs` parse **every** existing
  notes file.
- `make-manifest.mjs` takes `--notes-dir <dir>`: it writes `notes` (plain text of the tag's
  file) and `changelog` (newest 15 entries at or below the tag). `release.yml` passes
  `docs/release-notes`. The GitHub release body is unchanged (`--notes-file`).

### Rust (`crates/oxitide-app`)

- `updater.rs`: `UpdateInfo` gains `changelog: Vec<ReleaseEntry>` (the same shape as the
  parser's, serde DTOs mirrored in `api.ts`) and `skipped`; `changelog_between(raw,
  installed, offered)` orders with `update_state::compare_versions` (`X.Y.Z` and numeric
  prereleases; no new crate). `AppState.update` holds the found `Update` with its download:
  idle, running (a cancel `Notify` and the last progress) or ready (the bytes).
- `update_state.rs`: `config\updates.json` (`skipped`, `notes_seen`) and
  `config\update_resume.json`, both tolerant of missing or corrupt files (they reset to
  empty, like the other state files).
- Commands (all `NOT_EXPOSED` to the remote, all in `generate_handler!`):
  `check_for_update` (async, existing), `download_update` (async; resolves when the bytes
  are ready, fails with `cancelled` on Cancel), `cancel_update_download` (sync),
  `install_update` (async; needs ready bytes; writes the resume file), `get_update_status`
  (sync: the found update and phase, so a page reload, e.g. from `auth_restore`, recovers
  the badge), `skip_update` (sync), `get_whats_new` / `mark_notes_seen` (sync). Sync ones are
  listed in `SYNC_COMMANDS` with their reasons.
- Startup: the What's new decision in `main()` before the config loads, the debug-only
  overrides (`OXITIDE_UPDATE_ENDPOINT` → `UpdaterBuilder::endpoints`; `OXITIDE_UPDATE_AS_VERSION`
  → a `version_comparator` and the changelog's lower bound), and the skip check on the
  startup path. The UI reads the resume file (`take_update_resume`) before it restores the
  session and resumes playback after.

### UI (`ui/`)

- `vite.config.ts` plugin → `virtual:release-notes` (typed in `src/vite-env.d.ts`).
- `lib/releaseNotes.ts`: entry types, version compare, the inline tokenizer (bold, code,
  links; only `https:` links are clickable, GitHub issue links become chips; no `{@html}`).
- `lib/updates.svelte.ts`: the one update store (phase, info, progress, after-track arming,
  skip), over a backend interface: the real one calls `api`, the dev simulator fakes it.
- Components: `ReleaseNotesList.svelte` (entries, sections, timeline),
  `UpdateSheet.svelte` (review / what's new / history), `UpdateBadge.svelte` (caption pill
  or sidebar card). `Modal.svelte` gains a `wide` prop. `UpdatesSection.svelte` is
  rewritten for UF-D15; a `DeveloperSection.svelte` is mounted only when
  `import.meta.env.DEV`.
- `App.svelte`: the new toast and action, the sheet, the after-update check on start, and
  position ticks into the after-track observer (helper shared with `sleepTimer.svelte.ts`).
- Design docs: `ui/design/DESIGN.md` (badge, sheet, sections) and the Rack and per-mode
  notes where the caption band differs.

## 4. Out of scope

- Re-checking during a long session (today: once per start). Worth a later look, since
  people leave a player running for days.
- Translated release notes.
- Installing when OxiTide quits (needs `restart_after_install(false)` and a quit hook).
- Choosing an update channel, or offering 2.0 prereleases to 1.x installs.
- Update UI on the phone remote.

## 5. Testing

- **Automated:** `node --test scripts/release/release.test.mjs` (every notes file parses;
  legacy headings map; the heading check; plain text; manifest `changelog` cap and order);
  `cargo test` (changelog filtering, state files and their corrupt cases, resume expiry,
  the What's new decision for fresh / upgrade / major); vitest (inline tokenizer and link
  safety, `ReleaseNotesList` order and folding, store phases over a fake backend,
  after-track timing, `UpdatesSection`, badge states); `npm run check`, clippy, fmt and
  `scripts/i18n/check.mjs`.
- **Manual, three tiers** (checklist `plans/notes/2026-12-18-update-flow-smoke.md`):
  - **A, dev build, no release:** Settings → Developer → Simulate a 1.x / 2.0 update and
    Show What's new. Covers every screen and state with the bundled notes and a fake
    download. Restart opens What's new instead of installing.
  - **B, the real check:** `node scripts/smoke/update-server.mjs` serves a `latest.json`
    built by `make-manifest.mjs` from the real notes on `127.0.0.1`, offering the newest
    notes version; run the dev app with
    `OXITIDE_UPDATE_ENDPOINT=http://127.0.0.1:8787/latest.json` (the plugin accepts `http` in
    debug builds) and `OXITIDE_UPDATE_AS_VERSION=<an older version>`, so it checks as that
    install. Covers the plugin parse, `raw_json`, the version filtering, skip, the startup
    path and a failed download (no installer is served).
  - **C, a real install:** two release builds signed with the owner's key, built with the
    smoke overlay `tauri.smoke.conf.json` (endpoint on `127.0.0.1`, insecure transport
    allowed; never published): install N, serve N+1, then walk through download, signature
    check, Restart now, relaunch, resume and What's new. Repeat with After this track.
- **In the field:** the first 1.2.x after 1.2.0 (UF-D1).

## 6. Rollout

1. 1.2.0's own notes use the new headings (the first file under the heading check).
2. Release 1.2.0 from `release/1.x`, gate note in `plans/notes/`, merge into `main` and
   forward into `release/2.x`.
3. At least one 1.2.x before 2.0.
4. `docs/release-notes/v2.0.0.md` gets a `## Before you update` that states the one-way
   migration plainly.
