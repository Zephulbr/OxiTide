# Mixes page and Tag health: smoke checks

**Status:** open (built 2026-12-22 on `v2/tag-health-rules`; nothing here has been tried in the app yet)

What the automated checks cannot see. The rules were also run over a copy of the owner's library
(743 files) and history: *On repeat* 15 tracks, *Never played* 100 of the unplayed, 7 decades, 4 genres, 12 artists;
Tag health 5 issues (Blue Öyster Cult and Punk Rock spelled two ways, 341 files with several genres in one value,
one album with no year, one with no cover) and the likely compilations as a hint.

## Tag health

- [ ] The page opens with its sections; a row opens and closes, its `…` menu has *Edit tags…* and *Ignore*.
- [ ] *Use “Punk Rock”*: the dialog shows the old and the new genre by album; *Apply fix* writes, the row goes, and a
      second look at one of the files in the tag editor shows the new genre.
- [ ] *Tidy genres…*: change one value's pick, leave one with none ("Left as it is"), apply. The files keep their other
      tags; the genre mixes still make sense afterwards.
- [ ] *Review fixes*: untick one; only the others are written.
- [ ] *Mark as compilations…*: tick one or two; the 2020s mix no longer has their songs after the check runs again.
- [ ] Ignore the *Worth a look* row, then bring one album back from *Ignored*.
- [ ] *Rescan* is off while Local scans.

## Mixes

- [ ] *Mixes* is after *Tracks* in the sidebar with the layout already saved (not under *Show more*), and has the
      cassette, as TIDAL's *Mixes & Radio* does.
- [ ] A flow's waves (a bright line, hills behind it), the *Similar to* card's colour and the hover on the cards; the same covers on the mixes' own pages.
- [ ] Play a song on TIDAL that is also in the library, twice in the month: it joins *On repeat* and leaves
      *Never played* shortly after it ends.
- [ ] The artists' pictures (with the lookup on) or covers; an artist opens its mix.
- [ ] Home has one row of mixes; *See all* opens the page. TIDAL's rows follow it.
- [ ] Light theme, Studio and the Rack; a narrow window; with the queue docked.
- [ ] The phone: both mix entries have the cassette, *Local mixes* also lists the artist mixes.
