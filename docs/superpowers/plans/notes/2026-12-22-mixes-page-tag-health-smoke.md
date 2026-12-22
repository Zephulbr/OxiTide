# Mixes page and Tag health: smoke checks

**Status:** open (built 2026-12-22, PR #82; the Tag health rows and genres in search redone 2026-12-23 on
`v2/tag-health-visual` after the owner's first look, and not tried in the app yet)

What the automated checks cannot see. The rules were also run over a copy of the owner's library
(743 files) and history: *On repeat* 15 tracks, *Never played* 100 of the unplayed, 7 decades, 4 genres, 12 artists;
Tag health 4 issues (Blue Öyster Cult and Punk Rock spelled two ways, one album with no year, one with no cover) and,
as hints, 341 files with several genres in one value and the likely compilations.

## Tag health

- [ ] A closed row shows its change; a click opens it in place (one at a time), a right click and the open row's `…`
      have *Edit tags…* and *Ignore*.
- [ ] *Punk Rock*: pick the other spelling and back, leave a song out by its cover, *Change N files*. The row says it is
      saved, then goes; one of the files in the tag editor shows the new genre.
- [ ] *In-A-Gadda-Da-Vida*: type a year; the songs show it as it is typed, and the button waits for a whole year.
- [ ] *Zeit*: *Choose an image…* opens the file dialog; the chosen image shows on the row before anything is written.
- [ ] *Review fixes*: untick one; only the others are written.
- [ ] *Several genres in one value* and the compilations are under *Worth a look* and not in the count. Split one value,
      leave the others with none picked: only its files change, and their other tags stay.
- [ ] Mark one or two albums as compilations; the 2020s mix no longer has their songs after the check runs again.
- [ ] Ignore a row, then bring it back from *Ignored*.
- [ ] *Rescan* is off while Local scans.

## Genres in search

- [ ] Search "rock" in Local and in All: the genres with their numbers, above songs with "rock" in their names. One opens
      Tracks on that genre with the same number of songs; the filter there changes it; Back returns to the search.
- [ ] Albums' genre filter lists Pop, Rock and Metal, and no "Pop, Rock, Metal".

## Mixes

- [ ] *Mixes* is after *Tracks* in the sidebar with the layout already saved (not under *Show more*), and has the
      cassette, as TIDAL's *Mixes & Radio* does.
- [ ] A flow's landscape of waves, the *Similar to* card's colour and the hover on the cards; the same covers on the mixes' own pages.
- [ ] Play a song on TIDAL that is also in the library, twice in the month: it joins *On repeat* and leaves
      *Never played* shortly after it ends.
- [ ] The artists' pictures (with the lookup on) or covers; an artist opens its mix.
- [ ] Home has one row of mixes; *See all* opens the page. TIDAL's rows follow it.
- [ ] Light theme, Studio and the Rack; a narrow window; with the queue docked.
- [ ] The phone: both mix entries have the cassette, *Local mixes* also lists the artist mixes.
