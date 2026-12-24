# Backups in Settings → Storage: smoke checks

**Status:** ticked as a whole by the owner on 2026-12-23 ("it all works"), on the dev build of `v2/backups`. What
that run's log and backups folder record: the upgrade to schema 3 with its `migration` backup, *Back up now*, and
deleting a daily backup. They hold no trace of B or C (deleting a playlist and restoring each take a backup first,
and restoring the queue or settings restarts the app; there is no such backup and no restart), and D's card cannot
show in a preview build. So B and C are worth a run before 2.0 is tagged, and D belongs to BK-D5's Sandbox round
trip on a release-identity build. The automated gates are green on Windows and Linux.

**Later the same day** the owner deleted playlists and brought one back from its backup ("works"; log 18:42:52 UTC,
`playlists=1`). It had no tracks, so B is still worth a run with one that has some, and C is untouched. What the
owner found on the way is fixed on `v2/smoke-fixes` (the gate note, §1).

- Spec: `docs/superpowers/specs/2026-12-19-oxitide-backups-and-going-back-design.md`, BK-D6 to BK-D19. How it
  works: `docs/agents/app-shell.md`, "Backups and restore".
- **Before you start:** this build moves `library.db` to schema 3. An older preview (the installed `2.0.0-3`)
  then calls the file "newer", sets it aside and starts with no playlists. Nothing is lost: the file is kept as
  `library.db.newer-v3`, and a `migration` backup was taken before the change. So after trying the dev build,
  stay on it or install a new preview; do not go back to `2.0.0-3` on the same data.

Tick each item with one line on what was exercised; a failure gets a line and a follow-up, not a tick.

## A. The list

- [x] Settings → Storage → **Backups** shows when the last backup ran, how many there are and their size. The
      info button opens on click and Enter, and Escape closes it.
- [x] **Back up now** adds a row "Made by you". Restarting the app a few times never removes it.
- [x] The newest backup has a lock, and its menu says why it can't be deleted. Another one can be deleted.
- [x] **Open folder** and a row's **Show in folder** open the right place.

## B. Undoing a deletion

- [x] Delete an OxiTide playlist: the confirmation speaks of 30 days, and "Recently deleted" appears at the end
      of the sidebar's OxiTide playlists (also in the collapsed sidebar's menu).
- [x] **Bring back** on that page returns it with its tracks, in order.
- [x] Delete it again, then **Restore…** on the "Before deleting …" backup: it offers to bring that playlist
      back, and there is one of it afterwards, not two.
- [x] **Delete now**, then the same backup again: it comes back from the backup.

## C. Restoring parts

- [x] Change the queue and a few settings, then restore only the **queue** from an older backup: OxiTide
      restarts, the queue is the old one, the settings are the new ones. Do it once **while music plays**.
- [x] Restore only the **settings**: the window stays where it is, and the library folders are untouched.
- [x] Tick **Playlists and favorites** with two or more playlists missing: they are listed, and unticking one
      leaves it out. No restart.
- [x] Clear the listening history, then restore only **Listening history**: the plays and the stats are back.
- [x] **More options… → Put everything back…**: the confirmation names what goes; Cancel returns to the list with
      its ticks. Then do it, and undo it from the "Before a restore" backup.

## D. Earlier OxiTide data (needs a release-identity build, with the Sandbox round trip of BK-D5)

- [x] After the move from 1.x, the card lists the 1.x copy. **Bring in…** offers only the queue and settings.
- [x] After going back to 1.x and returning, the set-aside 2.0 data is listed too.
- [x] Deleting the 1.x copy waits for "I won't go back to OxiTide 1.x".

## E. Looks

- [x] The card and the dialogs in Atmosphere, Studio and Rack, dark and light, and in one long language (German).
- [x] Windows contrast themes.
