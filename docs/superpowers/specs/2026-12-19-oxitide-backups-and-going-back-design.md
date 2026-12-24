# OxiTide backups, restore and going back to 1.x (design)

- **Date:** 2026-12-19
- **Owner:** V
- **Status:** Agreed with the owner, 2026-12-19, on mock v5 (see §7), after reviews of mocks v1
  to v4. §3 shipped in 1.2.1 (2026-12-20), BK-D4 is in the 2.0 notes, and BK-D5 is built
  (2026-12-23, `docs/agents/app-shell.md`, "Coming back to 2.0"). BK-D6 to BK-D19 are part of 2.0
  (owner, 2026-12-23) and built (2026-12-23, `docs/agents/app-shell.md`, "Backups and restore"; §4.6).
- **Parents:** `2026-10-17-oxitide-v2-modular-sources-design.md` (V2-D16 migration, V2-D31
  backups), `plans/2026-11-29-v2-m7-migration.md` (M7-D1 to M7-D7),
  `2026-12-18-oxitide-update-flow-design.md` (UF-D2 "Before you update").
- **Ships in three steps:** 1.2.1 on `release/1.x` (§3), 2.0 on `release/2.x` (§4), 2.1 (§5).

## 1. Goal

Updating to 2.0 converts your data one way. Make that safe and easy to follow:

- someone who goes back to 1.x gets their 1.x data back, and their 2.0 data waits for them;
- the backups OxiTide already takes can be seen, understood, restored part by part and deleted;
- nothing is ever lost without the app saying so first.

## 2. What exists today

Read from the code on 2026-12-19 (`release/2.x` at the v1.2.0 forward merge).

- **The 2.0 migration backup** (`migrate.rs`, M7-D1). The first start of the release build
  copies the whole 1.x config folder into `config.v1-backup-<YYYY-MM-DD>` in the data root
  (`%APPDATA%\OxiTide`). The copy leaves out the audio cache, `logs/`, art thumbnails,
  `migration.*` run files and earlier backups. Every file is checked against a SHA-256
  manifest before anything is converted; if the copy fails, nothing is converted. The app
  never deletes it. `migration.json` in the data root records the outcome. A one-time notice
  names the folder.
- **Backup sets** (`library/backup.rs`, V2-D31). A set is a folder in `backups/` holding a
  copy of `library.db` (OxiTide playlists and their entries, local favorites, ignored
  tag-health issues), plus `history.jsonl`, `track_flags.json`, `session.json` and
  `config.toml`, each checked against a SHA-256 manifest. One set is taken daily and one
  before each risky operation. Retention keeps the newest 7 daily sets and the newest 5
  pre-operation sets. It never deletes an unreadable set, the newest good set of each kind,
  or a set the degraded marker protects (`retention_protection`, `may_delete`).
- **Not in any set:** `local.db` (rebuildable by a rescan), thumbnails, the audio cache,
  sign-ins (keyring), `remote.json`, `cast_devices.json`, `device_caps.json`, and
  `session.parked.json`.
- **Stats** are computed from `history.jsonl`; there is no stats file.
- **Library folders** live in `config.toml` (`[local] roots`, `[sources]`), so restoring
  settings today also rolls back the folder list.
- **What 1.x does with converted data.** 1.x expects `track_id: u64` where 2.0 writes
  `tidal:123`. The queue does not load (`session.rs` returns nothing), and history lines are
  unreadable. 1.x's `Config` has no catch-all field, so its first settings save rewrites
  `config.toml` without `[sources]` and `[local]`, and 2.0's sources and library folders are
  gone.
- **Two bugs in today's restore** (`library/restore.rs`, `LibraryBackups.svelte`):
  1. The box "Also restore session and history files" also restores `config.toml` and
     `track_flags.json`, because it restores every protected file in the set.
  2. The box starts unticked, while the backend's default and V2-D31 say on.

## 3. 1.2.1 (`release/1.x`)

- **BK-D1 — Going back is offered, never forced.** 1.2.1 checks for `migration.json` in its
  data root at the very start of `main()`, before it reads any config or state file. When the
  file is there, 1.x shows one dialog and nothing else runs until it is answered. It has no
  close button and no "use it anyway": running 1.x on 2.0's data loses the queue, leaves the
  history unreadable and wipes 2.0's sources and folders (§2).
  - With a `config.v1-backup-*` folder: **Put back my 1.x data** and **Quit**. The text says
    when 2.0 converted the data, that 1.x can't read it fully, and that 2.0's data is kept.
  - Without one: **Start fresh** and **Quit**. 1.x starts with default settings and no
    history; TIDAL favorites and playlists are on TIDAL and stay.
- **BK-D2 — Putting back sets 2.0's data aside whole.** Both choices first move 2.0's data
  into `v2-set-aside-<YYYY-MM-DD>` (`-2`, `-3`… when taken) in the data root. 2.0's data is:
  - every entry of the config folder;
  - on Windows, also `migration.*` and `backups/` in the data root, which there sits above
    the config folder (on Linux the config folder is the data root);
  - but not the audio cache files, `logs/`, local cover thumbnails (`cache/art`), the
    `config.v1-backup-*` folders and earlier set-aside folders. These are the same
    exclusions `migrate.rs` (`excluded`) makes, so both sides agree on what is data.

  Then:
  - put back copies the newest complete `config.v1-backup-*` into the config folder, after
    checking every file against its `manifest.json`. The backup folder itself stays;
  - start fresh leaves the config folder with only the excluded entries.
  - Every step is a same-volume rename or a checked copy (`.tmp` and rename), recorded in a
    journal. A crash re-runs to the same result. Nothing is deleted.
  - The audio cache stays where it is: a cache that either version can refill.
- **BK-D3 — Before you update items render their formatting.** `UpdateSheet.svelte` prints a
  Before you update item as raw text (`{warning}`), so bold and code show as `**` and
  backticks. Render it through `inlineTokens`, as the section items already are. 1.2.0
  installs keep the raw rendering, so 2.0's own Before you update stays plain text
  (`docs/release.md`).
- **BK-D4 — 2.0's Before you update says what protects you.** `docs/release-notes/v2.0.0.md`
  (PR #64) says the automatic backup comes first and where it is, that 1.x can't read the
  converted data, and that OxiTide 1.2.1 and later offer to put the backup back. That last
  claim is added only once 1.2.1 has shipped.

## 4. 2.0 (`release/2.x`)

### 4.1 Coming back to 2.0

- **BK-D5 — 2.0 takes its set-aside data back by itself.** The first start of a 2.0 build that
  finds `v2-set-aside-*` works like preview adoption (`adopt.rs`, M7-D2), with no dialog:
  1. back up the 1.x data in the root as the first run does (a new `config.v1-backup-*`);
  2. adopt the set-aside 2.0 data;
  3. add the plays 1.x recorded after the set-aside time (sorted, de-duplicated by track and
     start time), and unite the track flags;
  4. take the queue from whichever side wrote it last (M7-D4).
  - Settings come from 2.0's data. One notice says so: "Your OxiTide 2.0 data is back:
    playlists, sources and settings as on <date>, plus the <n> plays you made in 1.x since."
  - The notice offers no "Use my 1.x settings instead" (owner, 2026-12-19). Settings changed in
    1.x in the meantime can still be brought in by hand from the new 1.x copy (BK-D12).
  - The set-aside folder is kept and listed under Earlier OxiTide data (BK-D14), where it can
    be deleted.
  - **As built (2026-12-23),** what the rule above leaves open:
    - A 1.x queue counts as "wrote it last" only when 1.x really saved one: not when it is empty, and
      not when it is still the copy that going back put there.
    - Phones paired in 2.0 come back; one paired in 1.x since has to be paired again. The TIDAL
      sign-in is the one 1.x used last.
    - A going back that was stopped halfway is finished first, then the data is taken back.

### 4.2 What a backup holds

- **BK-D6 — Automatic backups always save every part.** Parts are chosen only when you restore,
  export (2.1) or press Back up now; never for automatic backups, so nothing is left out
  without you knowing. The parts, as the user sees them:

  | Part | Files | In 2.0 sets |
  |---|---|---|
  | Playlists and favorites | `library.db` | yes |
  | Listening history | `history.jsonl` (stats are computed from it) | yes |
  | Queue | `session.json`, plus `session.parked.json` (missing today) | yes |
  | Settings | `config.toml` without `[sources]` and `[local]` | yes |
  | Sources and library folders | `[sources]` and `[local]` of `config.toml` | yes |
  | Phones and devices | `remote.json`, `cast_devices.json`, `device_caps.json` | 2.1 |
  | Local index and analysis | `local.db` | exports only, 2.1 |

  - `track_flags.json` stays in sets but is not a part: it is a cache that refills.
  - Never backed up: sign-ins, the audio cache, thumbnails, anything on TIDAL.
  - Settings and Sources are one file: a restore writes only its part's tables and keeps the
    rest of the current file.

### 4.3 Restore

- **BK-D7 — One tick box per part, all unticked at first.** The dialog is titled "Restore from
  <date>" and asks "What do you want back from this backup?". Each part is one row with one
  line that says exactly what ticking it does, worked out by comparing the set with what you
  have now:
  - Playlists and favorites: "Brings back Road trip, which you no longer have. Your other
    playlists stay."
  - Queue: "Your 18 tracks are replaced by the backup's 42."
  - Settings: "Puts 4 settings back as they were on Dec 15." (a count of differing keys,
    never "As on <date>").
  - A part with nothing to change has no box and says "Same as now". Listening history says
    "Already in your history" when every play in the set is in yours. A part the data does
    not have says "Not in this data. Yours stay as they are."
  - When no part differs, the dialog says so and offers only Close.
- **BK-D8 — One rule makes a single tick enough.** Collections (playlists, favorites, history)
  only ever add what is missing; nothing of yours is removed. Single things (queue, settings,
  sources) can only be replaced. Restoring history alone is the "only stats" case.
  - Playlists are matched by OxiTide playlist id; a missing one is added whole. Favorites are
    a union. Plays are a union de-duplicated by track and start time (the preview adoption's
    merge).
  - **Pick playlists** appears only when two or more playlists are missing: ticking Playlists
    lists them, all ticked.
- **BK-D9 — More options… holds the one destructive choice.** A single danger button, "Put
  everything back…", under the line "Put everything back exactly as it was on <date>".
  - The text is built from the parts that differ only. For example: "The 6 playlists and 18
    plays added since Dec 15 are removed, Road trip comes back, and your queue and 4 settings
    go back too. OxiTide restarts." It never names a part that says "Same as now".
  - This is today's full restore, with its pre-restore set. There is no per-part Replace; if
    one is wanted later, it goes here.
- **BK-D9a — Putting everything back asks first (owner).** "Put everything back…" turns the
  same dialog into a confirmation step; it never opens a second dialog on top. The step:
  - is titled "Put everything back as it was on <date>?";
  - lists what goes, from the differing parts only: the playlists by name (up to about six,
    then "and N more"), the plays, the queue, the number of settings, the folders;
  - says what comes back;
  - says "Your current data is backed up first, so you can undo this from Backups." and that
    OxiTide restarts.
  - Its buttons are Cancel (back to the list) and a red "Put everything back". Ticks in the
    list are ignored on this path.
- **BK-D10 — A set taken before a change opens on undoing that change.** A set taken before
  deleting a playlist opens on "Bring back Road trip?", showing the playlist and "It comes back
  next to your playlists. Nothing else changes.", with Cancel and Bring back. The button
  "Restore something else from this backup", with a down arrow, opens the full list with Playlists
  ticked. The manifest gains the operation's subject (the playlist id and name), so the dialog knows what
  the change took.
  - **Never two copies.** A playlist is identified by its id wherever it comes from.
    - If the playlist is in Recently deleted (BK-D18), bringing it back from a backup
      undeletes it there. The dialog says "It's in Recently deleted, so it comes back from
      there, tracks and all."
    - If it is already in your playlists, the row reads "Same as now".
- **BK-D11 — Restore safely, restart only when needed.** The current data is backed up first
  (a pre-restore set, as today). Adding playlists, favorites or plays happens while the app
  runs. Replacing the queue, settings or sources, or putting everything back, restarts the app;
  the footer says so only when a ticked part needs it.
- **BK-D12 — Bring in 1.x data is the same list.** "Bring in…" on the 1.x copy opens BK-D7's
  list over that copy. It asks "What do you want to bring in from your 1.x data?". Queue and
  settings can be replaced; playlists and sources are not in 1.x data. History reads "Already in your history" when every 1.x play is in yours, which is
  the normal case after the migration. So the dialog never offers a change that does nothing.

### 4.4 The Backups section

- **BK-D13 — The list.** Settings → Storage → **Backups** (renamed from Library backups),
  described in one sentence: "Your playlists, favorites, history, queue, settings and library
  folders, saved every day and before a change."
  - The first row says when the last backup ran and how many backups there are, with their
    total size. Its info button carries the retention rule. It is a real button: it opens on
    click, Enter and tap, closes on Escape, and the text is announced. Never hover only.
  - One row per set, newest first.
    - A daily set leads with a relative date: "Today, 19:13", "Yesterday", then "Dec 15,
      23:16". There is no year in the current year; a set from an earlier year shows it
      ("Nov 28, 2025, 14:40").
    - A set taken before a change leads with what it was taken before ("Before deleting Road
      trip").
    - A set you made says "Made by you" and that it stays until you delete it.
  - Each set has a neutral leading icon: a calendar for daily sets, a bookmark before a
    change, a save mark for yours. Never a trash can.
  - The second line lists only what is inside: playlists, plays, size. Zero counts are left
    out. The app version is shown only when it differs from the running one.
  - The five newest show; "Show N older" opens the rest. Restore… is a button; Show in folder
    and Delete… are in the row's menu.
  - The header has Open folder and **Back up now**. Its sets (a new reason, `manual`) don't
    count towards the quotas and stay until deleted.
- **BK-D14 — Earlier OxiTide data.** A second card holds the 1.x copy ("OxiTide 1.x data,
  copied on <date>": Bring in…, Show in folder, Delete…), and after a round trip the set-aside
  2.0 folder.
- **BK-D15 — What can't be deleted, and the lock.**
  - With no problem standing: the newest set that restores is locked (if the newest is
    damaged, the newest readable one).
  - While a problem stands (BK-D17): only the sets from before it are locked. The newest-set
    rule does not apply then, because the newest set may hold the problem.
  - Every set that can't be deleted shows a lock, and its menu says why. Others don't.
  - A damaged set shows why it can't be restored and offers Delete… directly.
- **BK-D16 — Delete says what goes.** The confirmation names the set and says what does not
  change. It also says where its contents still are ("Road trip is still in Recently deleted
  until Jan 15, and in 6 older backups"). When the set is the last copy of something (a
  playlist that is in no other set, not in the library and not in Recently deleted), it says so
  and offers "Bring back Road trip first…". Deleting the 1.x copy needs the box "I won't go back
  to OxiTide 1.x".
- **BK-D17 — A problem with your playlists and favorites.** While the degraded marker stands:
  - the first row says since when;
  - the sets taken after it say "Taken after the problem began", carry no lock and can be
    deleted;
  - the sets from before it are locked;
  - one button restores from the newest set before it.
- **BK-D18 — Recently deleted playlists.** A deleted OxiTide playlist stays in Recently deleted
  for 30 days, whatever backup retention does, with Bring back and Delete now. This answers a
  playlist quietly ageing out of every backup; retention itself is unchanged.
  - **Way in:** a "Recently deleted" row, with its count, at the end of the sidebar's OxiTide
    playlists. It is shown only while something is in it. It opens a page of its own.
  - **Scope:** OxiTide playlists only. Deleting a TIDAL playlist goes through TIDAL and stays
    final, and its confirmation keeps saying so. An OxiTide playlist's delete confirmation
    changes from "This cannot be undone." to "It stays in Recently deleted for 30 days."
  - **Ids:** a playlist keeps its id while in Recently deleted, so bringing it back from there
    or from a backup (BK-D10) restores the same playlist and never makes a second one.

### 4.5 Words and look

- **BK-D19.**
  - No eyebrow text (no small labels over or under titles) and no box inside a box: lists in
    dialogs have separator lines only.
  - Never "library" for playlists and favorites (users read it as their music files).
  - Every line is a whole sentence through `t()`, with plurals.
  - The mock checked German widths for the card and both restore dialogs.
  - Screen readers: the part list is a group labelled by its question, and parts are native
    check boxes. Locks carry their reason as a label.

### 4.6 As built (2026-12-23)

What the rules above leave open:

- **Playlists that changed.** A playlist you still have but edited since is not a missing one, so a tick never
  touches it, and the part reads "You still have every playlist and favorite in this backup." instead of "Same as
  now." Only Put everything back returns it to how it was, and its confirmation names it.
- **A full history.** The history keeps a set number of plays. When it is full, older plays from a backup would be
  trimmed again at once, so the part says it is full and has no box.
- **What counts as a setting.** Where the window is, whether the first-start guide is done and the last search scope
  are neither counted nor put back. A setting newer than the backup keeps its value.
- **Folders in the list** that OxiTide did not make are shown and never deleted.
- **Earlier data** can't be deleted until the first run of 2.0 has finished with it.
- The rollback's third sentence is "These go back too: queue and 4 settings.": a list after a colon reads right in
  every language.

## 5. 2.1

- **Export backup… / Import backup…:** one file holding the parts you choose. Import opens
  BK-D7's list. This covers a new PC, a 2.x-to-2.x move, and 1.x data from another PC (history
  added or, under More options, replaced). Export and Import sit in the section header's menu
  with Open folder.
- **An import from another PC never copies what belongs to that PC:**
  - **Library folders:** each path is checked. Only folders that exist here are added, and
    the row says which are left out ("Adds E:\Music, the one of the backup's 2 folders that is
    on this PC. D:\Music isn't here and is left out."). Your own folders stay. This is the one
    case where folders are added, not replaced: another PC's list must never replace yours.
  - **Settings:** "Changes 11 settings to the backup's." The output device, the ASIO driver,
    the cache folder, hotkeys and the phone-remote port are skipped, and the row says they
    stay as they are on this PC.
  - **Local index and analysis:** local track ids come from the audio itself, so the index
    saves analysis only for "tracks that are also on this PC", whatever folder they are in.
- **Also copy daily backups to:** a second folder (OneDrive, USB, NAS).
- **Daily backups to keep:** 3, 7, 14 or 30 (7 by default).
- **Phones and devices** becomes a part. **Local index and analysis** travels in exports only.
- **Listening history as CSV**, on History → Stats rather than in Backups.

**Not doing:** choosing what automatic backups include (silent loss), backing up sign-ins (a
security risk), scheduled backup times.

## 6. Testing

- **Rust:**
  - 1.2.1's detection runs before any read (a test with a 2.0 root and no 1.x file read).
  - Put back and start fresh from every crash point of the journal.
  - The adoption of a set-aside folder: history merge, queue rule, a new 1.x backup first.
  - Part diffs (counts and lines) and the merge rules.
  - The Settings / Sources split writing only its tables.
  - Protection rules: newest readable when no problem stands; only the sets from before it
    while one does.
  - The "last copy" check, the manual reason outside the quotas, Recently deleted's 30 days.
  - One playlist id from Recently deleted and from a backup never makes two playlists.
  - 2.1: an import's path check, the skipped machine settings, the index matched by audio
    key.
- **UI:** component tests for:
  - the list: nothing ticked, same-as-now rows without boxes, Pick playlists only with two
    or more, the restart line;
  - the rollback sentence built from the differing parts only;
  - the confirmation step: same dialog, ticks ignored, Cancel back to the list;
  - the retention info button by keyboard;
  - the delete confirmations.
- **Owner smoke:**
  - 1.2.1: 1.2.1 → 2.0 → back to 1.2.1 (put back) → 2.0 again (taken back).
  - 2.0 backups: restore one part, undo a playlist deletion, delete a set, the locked state.

## 7. Mock

Mock v5 (local, gitignored) has scenes for:
- the current section, the proposed list, the row menu and the locked state;
- restore, More options, and the Put everything back… confirmation;
- undoing a change, delete, and Recently deleted with its sidebar way in;
- the 1.x copy, 2.1 and its import, 1.2.1's dialog, and 2.0 taking its data back.

It also has a German toggle. This spec stands without it.
