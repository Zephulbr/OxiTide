# V2: the Preview field log (plan)

- **Date:** 2026-11-30
- **Status:** Tasks 1–8 landed (branch `v2/preview-field-log`, merged into `release/2.x`; in
  `2.0.0-2`). Follow-ups from the first days of use below (branch `v2/field-log-followups`).
  Owner smoke open.
- **Spec:** `docs/superpowers/specs/2026-10-17-oxitide-v2-modular-sources-design.md`, V2-D4
  (side-by-side preview identity, landed in M0) and V2-D5 (parity gate). This plan adds no product
  decision; it is test tooling for the owner's daily use of the preview.
- **Smoke:** `notes/2026-11-30-v2-preview-field-log-smoke.md` (side-by-side install first).

## Goal

The owner tests 2.0 by using **OxiTide Preview** as their daily player next to 1.x. While they do,
the preview keeps a local, low-cost record of how the backend and the UI behave, so a UX or UI bug
the owner notices can be matched with what the engine, the TIDAL client and the webview were doing
at that moment. Nothing leaves the machine.

What it is **not**: gate evidence. V2-D5's perf parity comes from the controlled corpus
(`scripts/perf/`, release build, single app, foreground). Field numbers come from a desktop that
also runs a browser, games and 1.x; they find problems (slow starts, leaks over a day, underruns,
long frames, failing commands), which are then reproduced with the harness.

## Decisions

- **FL-D1 — on in preview builds, off otherwise.** `Identity.field_log` (preview `true`, release
  `false`). Also off for a perf session (`OXITIDE_PERF_SCENARIO`; the harness measures the app
  without it) and when `OXITIDE_FIELD_LOG=0`. No setting: a preview is a test build.
- **FL-D2 — one JSONL file per UTC day** under `<logs>/field/field-YYYY-MM-DD.jsonl`, next to the
  text log. 14 days kept (pruned at start), 32 MiB per day; past the cap only markers are written,
  after one `capped` row. The text log keeps 14 files in previews too (5 in release builds).
- **FL-D3 — never on a hot path.** Producers (the engine's perf hook on the decode/worker threads,
  commands, the tracing layer) serialize a row and send it on a channel; one thread
  (`oxitide-field`) writes and flushes. A full write never blocks playback.
- **FL-D4 — idle stays idle.** The writer thread sleeps in `recv_timeout` and wakes once a minute
  for the sample. The UI side observes passively (`PerformanceObserver`, error events) and never
  runs a rAF loop; its buffer flushes every 15 s only when it holds rows.
- **FL-D5 — what is recorded:**
  - `session` (version, build, OS, pid, identity) at start; `mark` for the startup milestones the
    perf harness already names (`config_loaded`, `player_built`, `ui_ready`, …) with ms since
    process creation;
  - every `AudioPerfEvent` (resolve, decode, info, output open, cache hit/miss, first PCM, advance
    gap, underrun) and `ttfs` (play command → first PCM, ≤ 30 s);
  - `sample` every 60 s: tree memory (working set, private), cumulative CPU ms of the app and of the
    WebView2 processes, cumulative desktop IPC events/bytes, cumulative warn/error counts, and the
    context (playback status, window visible, output mode, bit-perfect);
  - `log` for each WARN/ERROR tracing event (target + redacted message, ≤ 60 a minute);
  - from the UI: `route`, `long_frame` (≥ 150 ms, Long Animation Frames API, `longtask` fallback,
    with the route and the top script), `js_error` / `rejection` (deduped per minute),
    `invoke_slow` (≥ 1.5 s) and `invoke_error` (command name, duration, redacted message — never
    the arguments);
  - `marker` / `marker_note`: see FL-D6.
- **FL-D6 — "Mark a problem".** A preview-only tray item and in-app shortcut (Ctrl+Shift+M; also a
  button in Settings → Troubleshooting) write a `marker` row **at once** (time, source, route,
  playback context, a memory sample) and a matching `INFO` line in the text log, then open a small
  dialog for an optional one-line note (`marker_note`). The moment is captured even if the note is
  skipped.
- **FL-D7 — privacy.** Local files only, no upload, no network. Messages go through
  `diagnostics::redact` (URL queries, tokens, bearer values, the home directory) and are capped at
  1,000 characters. Track refs are kept (they are the owner's own plays, on the owner's disk); device
  nicknames are never recorded.
- **FL-D8 — the report.** `node scripts/field/report.mjs [--dir <logs>] [--days n | --since date]`
  reads the field files and the text logs and prints: sessions, startup marks, TTFS and advance gaps
  (p50/p95/max), cache hit rate, underruns, memory peak and growth per hour, CPU % by state, IPC
  while hidden, long frames by route, JS errors, slow/failed commands, grouped warnings, and every
  marker with the rows and text-log lines from two minutes before to one minute after it.

## Tasks

1. **Identity + logging.** `Identity.field_log`, `Identity.log_files_kept`; `init_logging` keeps
   that many text logs and adds the field layer (counts + `log` rows).
2. **`field_log.rs`.** Install (FL-D1), daily file + cap + pruning (FL-D2), channel writer +
   sampler thread (FL-D3/D4), row builders, the context provider set in `setup`, markers (FL-D6).
   Unit tests: rows are valid JSONL, the date rolls the file, the cap keeps markers, pruning keeps 14
   days, UI rows are filtered to the allowlist and redacted, warn/error rows are rate-limited.
3. **Hooks.** `perf::mark`, `perf::note_play_command`, `perf::audio_event` and `perf::emit_counted`
   forward to the field log when it is on (it is never on together with a perf session).
4. **Commands** (all async, all `NOT_EXPOSED` to the phone remote): `field_log_status`,
   `field_ui_events`, `field_marker_begin`, `field_marker_note`. `log_page_error` also writes a row.
5. **Tray.** "Mark a problem…" (`shell.json` `tray.markProblem`) in preview builds with the field
   log on: begins a marker, shows the window and emits `field_mark_requested`.
6. **UI.** `lib/fieldLog.svelte.ts` (status, buffer, observers, invoke timing hook used by
   `api.ts`), `MarkProblemDialog.svelte`, the shortcut in `App.svelte`, the Troubleshooting row.
   Tests: the buffer flushes and caps, slow/failed invokes become rows without arguments, the
   dialog sends the note.
7. **Report.** `scripts/field/report.mjs` + `report.test.mjs` (`node --test`).
8. **Docs.** `docs/agents/app-shell.md` and `perf.md`, `ui/design/DESIGN.md`, the smoke note.

## As landed (2026-11-30)

- **Rust:** `crates/oxitide-app/src/field_log.rs` (11 unit tests: day files and rollover, the cap
  keeping markers, pruning, UI row filtering and redaction, the WARN/ERROR budget, samples and the
  exit row). `perf.rs` gained `audio_fields` (the shared audio row shape) and crate-visible
  process sampling; `position_feed::window_hidden` feeds the context. `run_exit_work` ends with
  `field_log::finish()` (the `exit` row, waited for at most 500 ms).
- **Tray:** the item is built only while the field log runs, so a perf session's tray has none.
- **UI:** every `api.ts` call goes through `invokeHook.observed` (a plain call with no observer);
  `fieldLog.svelte.ts` is the observer. Untimed (they wait for the person or a set time):
  `fade_and_pause`, `local_add_folder`, `local_tags_pick_cover`, `oxitide_playlist_import`,
  `oxitide_playlist_export`, `lastfm_complete_auth`; their failures are still rows. The Settings
  row has no settings-search entry (preview only).
- **Text:** 8 `app.json` keys and `shell.json` `tray.markProblem`, machine drafts in all 23
  shipped languages via `apply-draft.mjs`; `check.mjs` stays at its 219 baseline warnings.
- **Report:** `scripts/field/report.mjs` (+10 `node --test` cases, added to CI's scripts job).
  Checked end to end on a synthetic folder (marker note, text-log line in the window, a broken
  line skipped, exit 2 without a field folder).
- **Gates run:** `cargo fmt --check`, workspace clippy `-D warnings` (and the app crate with
  `release-identity`), `cargo test --workspace` (app 962, also under `release-identity`),
  `npm --prefix ui run check` (0 errors), `npm --prefix ui test` (256 files, 2,236 tests),
  `node scripts/i18n/check.mjs` (0 errors), `node --test scripts/field/report.test.mjs`.
- **Not run:** the app itself (GUI, real account): smoke §1–§4.

## Follow-ups after the first days (2026-12-02)

The owner used `2.0.0-2` daily from 2026-11-30; the report over ~15 h of rows found:

- **Six underruns, all at a track change, all one cause** (fixed): the next track's prefetch
  failed to resolve (unavailable) moments into the current track, but the engine only skipped it
  at the advance, cold-starting the track after it under a running crossfade ("next track was not
  decoded ahead in time"). The worker now sets such a prefetch aside and decodes the track the
  skip lands on (`docs/agents/audio.md`, network resilience).
- **Report noise** (fixed): bridged `log` warnings kept the build machine's source path, so one
  symphonia warning made a group per build; the second process of a second launch, and a process
  closed by the installer, read "crashed or killed". The layer now drops `log.*` origin fields;
  the running copy writes `second_launch`; the report names startup-only endings apart (older
  rows are cleaned and classified in the report).
- **"Paused" at a full core for 14 min** was the analysis of 743 local files after a rebuilt
  `local.db`, not the player: samples now carry `ctx.busy` (`library_scan`, `analysis`) and the
  report shows those minutes as their own state.
- **More resources** (asked by the owner): threads, handles and I/O bytes (read / write / other)
  for the app and the webview in every sample, and a `disk` row for the cache, data and logs
  folders every 6 h. Network bytes are approximated by `other` I/O; an exact count (bytes the
  audio fetch and the TIDAL client move) and GPU use are not recorded.
- **Not a code change:** dev runs from other branches use the same preview data folder as the
  installed preview (that is how `local.db` met a newer build's schema and was moved aside).

## Follow-ups after two weeks (2026-12-16)

The report over 2026-12-02 to 2026-12-16 (`2.0.0-2`, then `2.0.0-3` from 2026-12-06): about
92 h of playback and 1,589 track changes in the installed build, gaps p50 44 ms (max 143 ms),
one underrun (at a play start while the cast picker browsed, not at a track change), no
dropout at a track change since the 2026-12-02 fix, no panic and no Windows error report.

- **Dev runs read as the installed build's problems** (fixed in the report): 43 of the sessions
  were `app:dev` runs in the shared folder, with every "page failed to draw", every script error
  and most "crashed or killed" endings (many end at exactly 2 h, an agent's background-command
  limit). The session row's `debug` flag tells them apart; the report leaves them out unless
  `--dev` is given. They also cost a real rescan: on 2026-12-06 the installed `2.0.0-2` met a
  `local.db` a dev build had migrated, moved it aside and rebuilt the index (the four
  `local.db.newer-*` copies left behind were deleted with the owner's leave).
- **"Paused, visible" webview CPU of 2–3 % (p95 22 %) on Settings and a playlist** was the window
  in use, not an idle loop: a DevTools profile of the installed `2.0.0-3` on Album, Settings
  (scrolled through) and a playlist at rest showed no timer, frame callback or animation, and
  every WebView2 process read 0.00 %; synthetic mouse movement over Settings cost ~9 % of a core.
  Samples now carry `ctx.input_idle_s`, and the report splits visible minutes into "in use"
  and "left alone".
- **Analysis minutes left untagged** (fixed): `busy` read `running` at the sampling instant,
  false between two tracks; it now also counts a minute in which tracks finished.
- **Noise** (fixed): symphonia's "skipped 4 bytes of junk" (once per TIDAL track, 1,750 rows)
  is no longer written or counted; the `disk` row's `data` held the 2 GB default cache, so it
  adds `own_mb` (data without the cache and logs) and the report shows that; slow commands and
  long frames that span a hidden page (a 5-minute `system_clock`) are not recorded.
- **Two installed sessions ended mid-track without a trace** (2026-12-03 ~18:42, 2026-12-07
  ~23:09): no panic in the log, no Windows error report, no shutdown. Asked the owner; open.
