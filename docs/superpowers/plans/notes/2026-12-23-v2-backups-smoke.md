# Backups in Settings → Storage: smoke checks

**Status:** open (built 2026-12-23 on `v2/backups`, on top of `v2/release-identity`). The automated gates are
green on Windows and Linux; the owner started on it in the dev build on 2026-12-23.

- Spec: `docs/superpowers/specs/2026-12-19-oxitide-backups-and-going-back-design.md`, BK-D6 to BK-D19. How it
  works: `docs/agents/app-shell.md`, "Backups and restore".
- **Before you start:** this build moves `library.db` to schema 3. An older preview (the installed `2.0.0-3`)
  then calls the file "newer", sets it aside and starts with no playlists. Nothing is lost: the file is kept as
  `library.db.newer-v3`, and a `migration` backup was taken before the change. So after trying the dev build,
  stay on it or install a new preview; do not go back to `2.0.0-3` on the same data.

Tick each item with one line on what was exercised; a failure gets a line and a follow-up, not a tick.

## A. The list

- [ ] Settings → Storage → **Backups** shows when the last backup ran, how many there are and their size. The
      info button opens on click and Enter, and Escape closes it.
- [ ] **Back up now** adds a row "Made by you". Restarting the app a few times never removes it.
- [ ] The newest backup has a lock, and its menu says why it can't be deleted. Another one can be deleted.
- [ ] **Open folder** and a row's **Show in folder** open the right place.

## B. Undoing a deletion

- [ ] Delete an OxiTide playlist: the confirmation speaks of 30 days, and "Recently deleted" appears at the end
      of the sidebar's OxiTide playlists (also in the collapsed sidebar's menu).
- [ ] **Bring back** on that page returns it with its tracks, in order.
- [x] Delete it again, then **Restore…** on the "Before deleting …" backup: it offers to bring that playlist
      back, and there is one of it afterwards, not two.
      Owner, 2026-12-23: "works", with a playlist that had no tracks (log 18:42:52 UTC, `playlists=1`). *Restore
      something else…* did not look like a button; it is one now (`v2/smoke-fixes`).
- [ ] **Delete now**, then the same backup again: it comes back from the backup.

## C. Restoring parts

- [ ] Change the queue and a few settings, then restore only the **queue** from an older backup: OxiTide
      restarts, the queue is the old one, the settings are the new ones. Do it once **while music plays**.
- [ ] Restore only the **settings**: the window stays where it is, and the library folders are untouched.
- [ ] Tick **Playlists and favorites** with two or more playlists missing: they are listed, and unticking one
      leaves it out. No restart.
- [ ] Clear the listening history, then restore only **Listening history**: the plays and the stats are back.
- [ ] **More options… → Put everything back…**: the confirmation names what goes; Cancel returns to the list with
      its ticks. Then do it, and undo it from the "Before a restore" backup.

## D. Earlier OxiTide data (needs a release-identity build, with the Sandbox round trip of BK-D5)

- [ ] After the move from 1.x, the card lists the 1.x copy. **Bring in…** offers only the queue and settings.
- [ ] After going back to 1.x and returning, the set-aside 2.0 data is listed too.
- [ ] Deleting the 1.x copy waits for "I won't go back to OxiTide 1.x".

## E. Looks

- [ ] The card and the dialogs in Atmosphere, Studio and Rack, dark and light, and in one long language (German).
- [ ] Windows contrast themes.
