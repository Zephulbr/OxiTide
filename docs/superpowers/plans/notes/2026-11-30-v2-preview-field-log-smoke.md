# V2 Preview: side-by-side install and field log smoke

- **Date:** 2026-11-30
- **Status:** Open (owner). Needs the real app, a TIDAL account and a person; nothing below has
  been run yet. The automated gates for the field log are in the plan's tasks.
- **Plan:** `docs/superpowers/plans/2026-11-30-v2-preview-field-log.md`. Spec V2-D4 (preview
  identity, M0) and V2-D5 (parity gate).

The preview is meant to become the owner's daily player next to the installed 1.x. Section 1 checks
that the two really are separate before any daily use; sections 2–4 check the field log. Tick each
item with one line on what was exercised (`AGENTS.md`, Workflow); a failure gets a line and a
follow-up, not a tick.

Build the preview installers with `npm --prefix ui run app:build` on `release/2.x` (or this
branch): **OxiTide Preview** NSIS and MSI under `target/release/bundle/`. Use the NSIS one.

## 1. Side by side with 1.x (first)

- [x] With 1.x **closed**, hash its data folder:
      `Get-ChildItem "$env:APPDATA\OxiTide" -Recurse -File | Get-FileHash | Sort-Object Path | Select-Object Hash, Path | Out-File "$env:TEMP\oxitide-1x-before.txt"`.
      2026-11-30, before the `2.0.0-0` preview install: 138 files.
- [ ] Install the preview (NSIS, per user). It gets its own Start menu entry and folder; the 1.x
      install and its shortcut are unchanged.
- [ ] First launch: the preview imports a copy of the 1.x data (`%APPDATA%\OxiTide Preview\import.json`
      lists the files), asks for a TIDAL sign-in by **paste-back** (no `tidal://` handler), and starts
      with no global hotkeys, scrobbling, Discord or phone remote on.
- [x] Use the preview for a while (play, change settings, queue edits), then quit it. Hash 1.x's
      folder again into `oxitide-1x-after.txt` and compare
      (`Compare-Object (Get-Content "$env:TEMP\oxitide-1x-before.txt") (Get-Content "$env:TEMP\oxitide-1x-after.txt")`):
      no differences. 2026-12-02, after ~1.5 days of daily use (`2.0.0-0`, then `2.0.0-2`; the
      preview still running, 1.x closed): no differences, 138 files, newest 2026-11-30 04:18.
- [ ] The preview's Start menu entry, taskbar button, window and tray icon show its own mark
      (orange rings, teal wave); 1.x keeps teal rings and an orange wave.
- [ ] Both open at once: each has its own window and tray icon ("OxiTide" / "OxiTide Preview");
      starting either again focuses its own window. Windows Credential Manager lists `oxitide` and
      `oxitide-preview` separately.
- [ ] 1.x still signs in by `tidal://` after the preview ran (the preview never took the handler).
- [ ] Play in only one at a time. (Exclusive or ASIO output can be held by one process; media keys
      go to the app that played last. Both stay open fine.)
- [ ] Uninstalling the preview leaves 1.x working and its data untouched. (Reinstall after.)

## 2. The field log records

- [ ] Settings → Troubleshooting shows **Field log** with the folder
      (`%APPDATA%\OxiTide Preview\logs\field`) and a **Mark a problem** button.
- [ ] After a few minutes: today's `field-YYYY-MM-DD.jsonl` holds a `session` row, startup `mark`
      rows (`config_loaded` … `ui_ready`), one `sample` a minute, and per play `ttfs` and `audio` rows.
- [ ] Tray → **Mark a problem…** with the window hidden: the window opens on the note dialog. Type a
      note, Save: "Problem marked". The file has a `marker` row (with `ctx`: status, track, position)
      and a `marker_note` row; the text log has a `field log: problem marked` line at the same time.
- [ ] Ctrl+Shift+M, also while typing in the search box: the same dialog. Close without a note: the
      toast still says marked; the file has the `marker` row and no note.
- [ ] (2026-12-02 build) Samples carry `app_threads`, `app_handles` and `app_io_read` /
      `_write` / `_other`; a `disk` row appears ~2 min after start; starting the preview again
      while it runs writes `second_launch`, and the report lists that second process as "second
      launch, handed to the running copy"; during a local scan or analysis the samples' `ctx.busy`
      names it.
- [ ] (2026-12-16 build) Samples carry `ctx.input_idle_s`, and the report's visible states read
      "in use" while you move the mouse over the window and "left alone" after a minute without
      input; the `disk` row has `own_mb`; no "skipped 4 bytes of junk" rows appear while TIDAL
      plays; the report's header counts the dev runs it left out.
- [ ] Quit from the tray: the last row of the session is `exit`. End the process in Task Manager on
      another run: that session has no `exit` row.
- [ ] `node scripts/field/report.mjs` prints the sessions (one "crashed or killed"), time to first
      sound, gaps, memory, CPU by state, and both markers with the rows and text-log lines around
      them. `--json` prints the same as JSON.
- [ ] A failing command shows up: go offline (`scripts/smoke/` network toggle), open an album that
      is not cached, come back online. The report lists the failed command with its message and no
      arguments.

## 3. It costs nothing noticeable

- [ ] Paused, window hidden to the tray for 15 minutes: the report's "paused, hidden" row reads well
      under 1 % of a core for the app and about 0 for the webview, and no events per minute.
- [ ] Playing hidden for 15 minutes: "playing, hidden" events per minute stay at the track-change
      rate (position ticks are held while hidden).
- [ ] Nothing felt different in daily use (scrolling, seeking, track changes). If something did,
      mark it.

## 4. Off where it must be off

- [ ] `$env:OXITIDE_FIELD_LOG = "0"` before launching the preview from a shell: no new rows that
      run, no tray item, no Settings row.
- [ ] A perf scenario (`scripts/perf/run-scenario.ps1 -Scenario S11`) writes no field rows and the
      tray has no "Mark a problem…" during it.
