# Update flow and release notes Implementation Plan

> Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** show what's new before and after an update, keep an update visible until it is
handled, download while the music plays, and restart when it suits the listener, back where
they left off (1.2.0, before 2.0).

**Architecture:** one Node parser turns `docs/release-notes/*.md` into entries. The release
pipeline puts them in `latest.json` (`changelog`), and the UI build bundles them. Rust
filters the manifest's entries and splits download from install. One UI store drives the
caption badge, the sheet and Settings.

**Spec:** `docs/superpowers/specs/2026-12-18-oxitide-update-flow-design.md` (decisions
UF-D1…D17).

**Branch:** `feat/update-flow` off `release/1.x` (worktree `.claude/worktrees/update-flow`),
then a PR into `release/1.x` (ask the owner before pushing).

**Status (2026-12-18):** steps 1–22 done on `feat/update-flow` (owner's go the same day).
The heading check runs as a `release.test.mjs` test, which the release workflow's gates
already run before building; `docs/release-notes/v1.2.0.md` is drafted in the new shape
(the version bump stays with the release step). Local gates and CI (run 50280226918) green;
owner smoke A–C passed (`plans/notes/2026-12-18-update-flow-smoke.md`). Open: 25–26, and the
smoke's tier D in the field.

---

## Phase 1 — Notes parser and manifest

- [x] **1. Parser** — `scripts/release/notes.mjs`: `parseNotes(md, version)` (summary, the
  disclaimer dropped, `Before you update`, sections mapped to new / improvements / fixes per
  UF-D3, items `{ lead, text, issue? }`, prose paragraphs as lead-less items), `plainText`,
  `checkHeadings`. Tests in `release.test.mjs`: every file in `docs/release-notes/` parses
  with a summary and at least one item; legacy headings map; Install / Known limits never
  appear; the heading check fails a ≥ 1.2.0 file with a stray heading and passes the old
  ones.
- [x] **2. Manifest** — `make-manifest.mjs --notes-dir`: `notes` = plain text of the tag's
  file (falls back to "OxiTide X.Y.Z" without one), `changelog` = newest 15 entries at or
  below the tag, newest first, versions compared numerically. Tests for both.
- [x] **3. Workflow and docs** — `release.yml` passes `--notes-dir docs/release-notes` and
  runs the heading check before building; `docs/release.md` gets a "Release notes" section
  (shape, the three headings, Before you update, what the app shows).

## Phase 2 — Rust (`crates/oxitide-app`)

- [x] **4. State files** — `update_state.rs`: `config\updates.json` (`skipped`,
  `notes_seen`) and `config\update_resume.json` (`from`, `to`, `playing`, `at`); missing or
  corrupt files read as empty. Tests, including corrupt input and resume expiry (10 min).
- [x] **5. Changelog** — `ReleaseEntry` DTOs; `changelog_between(raw_json, installed,
  offered)` (newer than installed, up to offered, newest first, `semver`); `UpdateInfo`
  gains `changelog`. The startup path skips a skipped version (no event). Debug builds
  only: `OXITIDE_UPDATE_ENDPOINT` replaces the endpoint (`UpdaterBuilder::endpoints`) and
  turns the startup check on, logged at warn. Tests for the filter (none newer, gaps,
  a prerelease in the list, a malformed entry skipped).
- [x] **6. Download / install split** — download state in `AppState` (idle / downloading
  with abort handle / ready with bytes). Commands `download_update` (async, progress
  events, `cancelled` on abort), `cancel_update_download`, `install_update` (needs ready
  bytes; writes the resume file; then the current Windows/Linux paths), `get_update_status`,
  `skip_update`. Each one goes into `generate_handler!`, `NOT_EXPOSED` (`remote/rpc.rs`) and,
  if sync, `SYNC_COMMANDS` with its reason. Mirror the DTOs in `api.ts`.
- [x] **7. What's new** — `get_whats_new` (`none` / `toast` / `sheet`, plus `since`: fresh
  install, upgrade from a pre-1.2 config, same major, new major) and `mark_notes_seen`.
  Tests for each case.
- [x] **8. Resume** — after the session restore, read and delete the resume file; when it
  qualifies (UF-D12), start playback. Test the decision function.

## Phase 3 — UI (`ui/`)

- [x] **9. Bundled notes** — Vite plugin in `vite.config.ts` → `virtual:release-notes`
  (files up to the workspace version), typed in `vite-env.d.ts`; `lib/releaseNotes.ts`
  (types, version compare, inline tokenizer: bold, code, links; only `https:` clickable;
  GitHub issue links become chips). Tests (`releaseNotes.test.ts`): tokenizer, link safety,
  ordering.
- [x] **10. Store** — `lib/updates.svelte.ts`: phase (idle / available / downloading /
  ready / scheduled / skipped / current), info, progress, actions, recovery from
  `get_update_status`, over a backend interface (real `api` backend; dev simulator with a
  fake download). Tests over a fake backend for every transition, cancel and skip.
- [x] **11. Notes list** — `ReleaseNotesList.svelte`: entries (newest open + tag, others
  folded to one line), sections in kind order with the centred heading and the timeline
  (UF-D9), issue chips via `api.openExternal`. jsdom test: order, folding, chips.
- [x] **12. Sheet** — `UpdateSheet.svelte` (review / what's new / history; footers per
  phase, UF-D8, UF-D14, UF-D15), `Modal.svelte` `wide` prop. jsdom test: footer per phase,
  Before you update notice, Escape closes.
- [x] **13. Badge** — `UpdateBadge.svelte`: caption pill left of `WindowControls` when
  `data-chrome="custom"`, else the sidebar card above Settings; never in the mini player;
  progress updates in place (no re-mount; the prototype's re-render bug). Test: states and
  placement.
- [x] **14. After this track** — extract the end-of-track timing from
  `sleepTimer.svelte.ts` into a shared helper (sleep timer tests stay green); arming in the
  store; App feeds position ticks; on fire: the sleep fade, next item paused at 0, install.
  Tests: timing with and without crossfade lead, the last-track case, pause keeps it armed.
- [x] **15. App wiring** — the toast with What's new (replacing Open settings), the sheet
  mount, the What's new decision on start, status recovery after a page reload.
- [x] **16. Settings** — rewrite `UpdatesSection.svelte` (UF-D15) and its test; Release
  notes row; both rows in `lib/settingsIndex.ts`; `DeveloperSection.svelte` mounted only
  when `import.meta.env.DEV` (Simulate 1.x / 2.0, Show What's new).
- [x] **17. Text** — keys in `locales/en/app.json` + translator notes; machine drafts for
  every shipped language (`apply-draft.mjs`); `node scripts/i18n/check.mjs` green. The
  Developer card's text also goes through `t()` (it is still visible text), with notes
  saying it is dev-only.
- [x] **18. Design docs** — `ui/design/DESIGN.md` (badge, sheet, section headings and
  timeline, tones); Rack and per-mode notes where the caption band or the sidebar differ.

## Phase 4 — Test tooling and docs

- [x] **19. Local manifest server** — `scripts/smoke/update-server.mjs`: builds a
  `latest.json` with `make-manifest.mjs` (real notes, a chosen `--version`, an optional
  bundle dir for tier C) and serves it on `127.0.0.1:8787`.
- [x] **20. Smoke overlay** — `crates/oxitide-app/tauri.smoke.conf.json` (endpoint on
  `127.0.0.1`, `dangerousInsecureTransportProtocol`), used only by the tier C recipe; a note
  in `docs/release.md` that it must never be used for a published build.
- [x] **21. Agent docs** — `docs/agents/app-shell.md` (updater paragraph: changelog,
  download/install split, state files, resume, debug endpoint), `docs/agents/ui.md` (store,
  sheet, badge, Developer card).
- [x] **22. Smoke checklist** — `plans/notes/2026-12-18-update-flow-smoke.md` with tiers
  A, B, C (spec §5), each step a line to tick.

## Phase 5 — Gates and release

- [x] **23. Gates** (local, 2026-12-18; results in the smoke note; CI run 50280226918 green) — `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D
  warnings`, `cargo test --workspace`, `npm --prefix ui run check`, `npm --prefix ui test`,
  `node --test scripts/release/release.test.mjs`, `node scripts/i18n/check.mjs`.
- [x] **24. Owner smoke** — tiers A–C on Windows; Linux AppImage tier B (sidebar card).
  Passed 2026-12-18: A–C run on Windows with the server log as evidence (smoke note); the
  Linux sidebar card ticked in A; no Linux AppImage tier B run was recorded.
- [ ] **25. Release 1.2.0** — `docs/release-notes/v1.2.0.md` in the new shape (first file
  under the heading check), version bump, gate note, PR into `release/1.x`, then `main` and
  the forward merge into `release/2.x` (`docs/release.md`, "Branches").
- [ ] **26. Follow-up** — at least one 1.2.x before 2.0 (UF-D1); `v2.0.0.md` gets its
  Before you update.
  - 2026-12-19: `docs/release-notes/v2.0.0.md` drafted on `release/2.x` (branch
    `docs/v2.0.0-notes`): Before you update states the one-way migration (backup
    `config.v1-backup-<date>`, checked before converting; 1.x cannot read the converted
    files; Preview adoption), plus New / Improvements from the V2 spec's scope. Owner review
    and a final pass before tagging `v2.0.0`. Open: the 1.2.x.
