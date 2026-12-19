# V2 Artists pages: the name index, Date added and the jump (owner smoke)

**Status:** Built on `v2/artists-index` (from `release/2.x`); owner smoke open.

The owner's redesign of 2026-12-18, chosen from HTML mocks (direction "B, liner notes"). It
replaces UP plan T6's outline letters and rail on both Artists pages (Local → Artists and TIDAL's
Profiles; T6's checks in `2026-12-08-v2-ui-polish-smoke.md`). The look is in `ui/design/DESIGN.md`
("The Artists pages"). What changed:

- The sort picks the layout. Name A–Z and Z–A: an index on the left, each section's letter in a
  column of its own, and a panel for the artist under the pointer. Date added: the round portraits
  in a plain grid, no letters.
- Local gains Date added: newest first by the day an artist's first track arrived (the index's
  `track_added`, which survives moves and tag edits; `ArtistQuery.sort`, `ArtistSort::RecentlyAdded`).
- Both pages remember their sort under the track lists' setting, now "Remember sorting".
- Sections: "#" first (numbers and symbols, in number order), A to Z, a globe for other scripts;
  "The" files under the next word. Sections are worked out with the collator that sorts the list,
  so one can never split. Before, numbers, other scripts and letters like Ø or Ł all became "#" at
  different places in the list, and the repeated key made the page fail to draw.
- The jump: a section's letter opens every section as a big letter with its count, always 28 keys.
- Portraits: names on two lines (the whole name on hover), a gap between a collage's four covers,
  and the initial instead of the music note for an artist with no picture.
- The panel: Play, Shuffle, Open, the albums uncropped, and the most played tracks (Local, from the
  play history, `get_artist_top_plays`) or TIDAL's top tracks.

Before starting: Local with a few artists, some with a picture, some with four album covers and no
picture, one with neither; a TIDAL account with favorite artists; some play history.

## Checks

- [ ] Local → Artists opens by name: the index on the left, the panel beside it showing the first
      artist. Each section's letter sits in its own column; scrolling a long section keeps its
      letter in view.
- [ ] Resting the pointer on a row shows that artist in the panel, in its colour (Dynamic colour
      on); sweeping across rows on the way to the panel does not change it. A click opens the
      artist's page.
- [ ] A Local artist's panel: the album and track counts, up to four albums uncropped (a click
      opens the album), and "Most played" with play counts for an artist you have played. Play
      plays all their tracks in album order; Shuffle shuffles them; a most played track plays the
      artist from it; Open opens the page.
- [ ] A TIDAL artist (Profiles, Name A–Z): the panel shows their albums and "Top tracks"; Play
      plays the top tracks, as the artist page does. Your profile is the first row, with no letter.
- [ ] "The …" artists are under the next word's letter with "The" set lighter. An artist whose
      name starts with a number is under "#" at the top (at the bottom in Z–A).
- [ ] A section's letter opens the jump over the list: 28 keys, empty ones faded, each with its
      count, the one it opened from in the accent. Arrows move, Enter jumps, Esc closes; a click
      jumps and focuses that section's first artist.
- [ ] Arrows move between rows, and typing a letter with a row focused jumps to its section.
- [ ] Date added (Local and TIDAL): the plain grid of portraits, no letters. Local lists the artist
      whose first track arrived last first. Long names take two lines; hovering shows the whole name.
- [ ] A collage shows a gap between its four covers; an artist with no picture and no covers
      shows its initial, not a music note.
- [ ] Leave and come back: each page opens in the sort you left it in. Restart the app: with
      Settings → "Remember sorting" on "Always", the sort is still there; on "Until restart" the
      pages open in their defaults (Local by name, TIDAL by Date added).
- [ ] Open the queue on a small window: the panel gives way and the index stands alone; no jump
      while the queue glides.
- [ ] Hi-Fi Rack: Date added draws records; the index and the panel read correctly in the rack's
      page area.
