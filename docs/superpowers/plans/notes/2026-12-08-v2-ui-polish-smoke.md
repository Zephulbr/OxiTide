# V2 UI polish: owner smoke

**Status:** Built on `v2/ui-polish` (from `release/2.x`), tasks T1–T8 of
`plans/2026-12-08-v2-ui-polish.md`, each checked in the dev app over WebView2's debugging port;
merged into `release/2.x`. Owner smoke passed 2026-12-17: all 43 checks below, the follow-ups
included.

Before starting: a signed-in TIDAL account, Local with at least one folder on a USB drive, and the
tag health page showing at least one issue with a one-click fix.

## T1: albums with no album artist

- [x] Local → Albums: The Runaways' albums show "The Runaways" and sort under R, not first with
      no artist.
- [x] Local → Artists lists The Runaways; their page shows those albums.

## T2: search scope

- [x] Home's search field says "Search your sources" (or "Search Local" for the scope last
      picked), never "Search TIDAL" while Local is searched too.
- [x] Explore: All / TIDAL / Local switches what is searched (Local only: no TIDAL request, no
      TIDAL block). The scope is kept after a restart.
- [x] With TIDAL off, only Local is searched and the field says so.

Owner smoke follow-up, 2026-12-08 (the switch looked generic and sat too close to the chips;
leaving Explore lost the search):

- [x] Explore's scope is a lip hanging from the field. Picking TIDAL or Local slides the thumb, which
      takes the source's colour (TIDAL cyan, Local amber). The field's icon becomes the source's
      mark, and the light behind the field moves to that source's colour; All spreads both lights.
      The lip follows the field's hover and focus. With Windows' reduced motion on, the light
      fades instead of gliding.
- [x] Home's search field holds the scope at its end: three icons, the picked one opening its name
      in its source's colour. The field's icon and the light behind it follow, as on Explore. The pick
      is the same as Explore's (change it on one, see it on the other), and Ctrl+Tab steps it on
      Home too. A long typed query never runs under the icons.
- [x] Settings → Sources: TIDAL's card carries the TIDAL mark.
- [x] Search, open Home, then the sidebar's Explore (or Ctrl+F): the search, its scope and its
      results are back. The × at the field's end (or Esc) empties it, and Explore then opens
      empty.

Second follow-up, 2026-12-08 (the lip looked patched on; results didn't show the TIDAL mark; the
white focus ring fought the light; the chips could sit beside the lip; the recent-searches dropdown
looked out of place over the lip):

- [x] Explore: the field and lip read as one shape, with no line across the join and no darker band
      where they meet; hover lifts both.
- [x] Focus Explore's field, then Home's, on All, TIDAL and Local: the outline (lip included) takes
      the scope's colour (neutral on All), a soft wash of it lies just inside the edge, and the light
      behind brightens; no white ring. Tab to the field from the keyboard: the same.
- [x] Explore → All with results: each source's block opens with its mark in its colour.
- [x] Explore with an empty field: the recesses either side of the lip hold the recent searches (left)
      and suggested artists (right) as words with one mark each, not chips, level with the keys; a
      narrow window puts them back in one row under it.
- [x] Explore, with a few recent searches: focus the field. Both of the lip's sides slide out to the
      field's edges and the steps straighten, opening a pocket with the recent searches left of the
      keys (the chips there step aside) and only the suggested artists right of them; the open
      shape's bottom corners match its top ones. Esc closes it with the cursor still in the field;
      a click on the field opens it again. The recent searches stay put while the outline opens
      round them (no blink). Type: the matching ones move first, the others stay listed, and the
      suggested artists stay on the right. Arrow keys pick
      one (it scrolls into view) and Enter searches it; a click does too; × forgets them all; Esc or
      leaving the field runs the shape back. Home keeps its dropdown.

## T3: keyboard shortcuts

- [x] Ctrl+Tab steps the scope forward, Ctrl+Shift+Tab back, also while typing in the search
      field.
- [x] Settings → System → Keyboard shortcuts: rebind one action, use the new key, then Reset. A
      key another action holds, a text-editing key (Ctrl+C, Enter) or a fixed one (Ctrl+0, the
      zoom keys) is refused with the reason.

Owner smoke follow-up, 2026-12-08 (Reset acted at once; no key for Now Playing; the global hotkeys
took the zoom keys):

- [x] Change a key, then Reset to defaults: a dialog asks first; Cancel keeps the key, Reset to
      defaults restores them all.
- [x] With a track loaded, N opens Now Playing and closes it again; it does nothing while typing in
      a field or with nothing loaded. The key can be rebound like the others.
- [x] Settings → System → Global hotkeys: recording Ctrl+=, Ctrl+− or Ctrl+0 (or Ctrl+C) is refused
      with the reason, and the old binding stays. So is a key a keyboard shortcut already has (Q:
      "is the keyboard shortcut for Show / hide the queue"), as the shortcuts already refuse a
      global hotkey's key.

## T4: quality in lists

- [x] Local → Tracks: the quality column shows the whole format ("FLAC · 24-bit · 96 kHz"), cut to
      the short form only in a narrow window.
- [x] TIDAL lists: hi-res tracks read MAX, not LOSSLESS. Play a track for a few seconds: its row
      then shows the bit depth and rate it played at (Settings → Playback → quality badge
      "Detailed"), the tier's standard values before that. "Compact" shows the tier only.
- [x] An OxiTide playlist: TIDAL entries carry the tier badge, and local entries their format.

Owner smoke follow-up, 2026-12-08 (the badges looked cluttered and generic; detailed mode
repeated the tier word the player bar already shows):

- [x] Detailed mode, a TIDAL list and Local → Tracks: no tags, only the numbers. The rates end
      flush and the depths line up down the list ("44.1 kHz  16-bit" over "192 kHz  24-bit").
      Lossless and hi-res rows are in the tier colour, and lossy files ("320 kbps") are grey.
      Hovering shows the whole line ("MAX · 96 kHz · 24-bit", "FLAC · 96 kHz · 24-bit"). An
      unplayed Max track shows "24-bit" with the rate slot empty.
- [x] Compact mode: LOSSLESS is coloured text and MAX is coloured with an outline, the two
      starting level; AAC is grey. Local rows keep their numbers.
- [x] Narrow the window below about 1180px of list width: the readout shortens to "24/96".
- [x] The player bar, Now Playing and Settings still say MAX / LOSSLESS.
- [x] The readouts (and compact mode's words) sit centred under the Quality heading and still
      line up row to row. Play an unplayed Max track: its row fills in its rate at once and keeps
      it after a restart.

## T5: Folders

- [x] Local → Folders: one card per drive (name, track count, length); a folder's rows show their
      cover, count and an Album pill where the folder is one album.
- [x] The breadcrumb leads back up; Back/Forward keep the trail.
- [x] Unplug the USB drive: its card says it is away; plug it back and it returns.

Owner smoke follow-up, 2026-12-09 (one cover showed little of what a drive holds):

- [x] Local → Folders: a drive with four or more covers shows its four most used two by two; one
      with fewer shows its main cover alone, and one with none the drive mark.

## T6: artists

- [x] Local → Artists and Profiles (name order): one flowing grid with a letter tag on each
      letter's first artist; the letter row jumps to a letter.
- [x] An artist with no picture and four albums shows a 2×2 cover collage.

Owner smoke follow-up, 2026-12-09 (Metallica's page showed one cover; the letter tags and row
looked off):

- [x] Local → Metallica (or any pictureless artist with four covers): the page's portrait is the
      same 2×2 collage as on the grid.
- [x] Local → Artists and Profiles (name order): each letter's first artist has a large outlined
      letter behind it, framing the picture; hovering the artist brings the outline up.
- [x] The rail on the right lists only letters with artists, all one size. Moving the pointer down
      it magnifies the letters near it like a dock. The letter in view is in the accent on a pill
      that glides as you scroll; a click scrolls to that letter, focuses its first artist and
      flares its outline. With Windows' reduced motion on, nothing glides or grows.

## T7: tag health

- [x] A row's fix button says its change ("Set album artist to “…”", "Number tracks in order");
      a long value is cut, with the whole text on hover. Clicking it still shows the change first
      and writes only on Apply.
- [x] Edit tags… opens the editor with the change filled in; Ignore is the quiet text button.
- [x] In a wide window the actions sit by their album (the list stops at 960px).

## T8: Settings → Sources

- [x] The cards stack full width. Each header holds the state chip, Default or Make default, the
      arrows and the switch; Make default and the arrows work, and focus stays on the arrow used.
- [x] TIDAL's Account row says "Signed in as <your profile>"; TIDAL has no Remove.
- [x] Local: Artwork and Analysis are folded with a summary; searching "missing covers" opens
      Artwork and rings the row.
- [x] Turn one source off: its card says its favorites stay; the other's switch locks with the
      reason.
