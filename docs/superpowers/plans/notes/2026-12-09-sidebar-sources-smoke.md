# Sidebar sources block: owner smoke

**Status:** open. Built on `v2/ui-polish` and checked in the dev app (Atmosphere):
- Stacked, with the old My Collection layout migrated into TIDAL's pages (Feed first);
- Arrange sidebar;
- the Switcher;
- the rail flyout.

The 2026-12-10 commit (markers, Track keys, motion) was checked the same way: the paused record,
the Switcher's plate and cross-fade, the Stacked glide from the bottom of TIDAL's tree (frozen at
70 and 200 ms), the rail keys, the page pill, the drag dwell's sweep, and the light theme and
Studio Black by their tokens.

Spec `../../specs/2026-12-09-oxitide-sidebar-sources-design.md`, plan
`../2026-12-09-sidebar-sources.md`.

## Checklist

- [ ] **Migration:** your old My Collection order and line show as TIDAL's pages, with Feed first,
  and Show more works.
- [ ] **One source open (Stacked):**
  - clicking Local's name opens it and closes TIDAL;
  - opening a Local album from Home opens Local;
  - opening a TIDAL album opens TIDAL.
- [ ] **Home and Explore** stay with TIDAL turned off in Settings → Sources.
- [ ] **Icons and closing** (2026-12-16): TIDAL's mark and Local's drive sit before their names in
  Stacked, the rail flyout and Arrange; the record, ring or dot takes the icon's place. Clicking
  the open source's name closes it (both rows closed); clicking it again, or opening one of its
  pages, opens it.
- [ ] **Markers** (2026-12-10):
  - the record shows on TIDAL while a TIDAL track plays, and on Local while a local one plays;
    it turns while playing and stops, still shown, on pause;
  - a rescan fills Local's ring, with "Scanning n%" at the row's end; while a local track plays
    the record shows instead and the words still count;
  - unplugging a library drive shows the amber dot and "Drive not connected";
  - a source at rest shows only its icon.
- [ ] **One record** (2026-12-16):
  - play a TIDAL playlist from its sidebar row with TIDAL open: only the row's record turns, and
    TIDAL's name has none (in the Switcher its name sits in the key's middle);
  - open Local: the record moves to TIDAL's name or key; open TIDAL again: back to the row;
  - close the playlist's folder, or set the tree's filter so it hides the row: the record moves to
    TIDAL; scrolling the row out of view leaves it on the row;
  - play an OxiTide playlist: only its row turns, whatever source is open;
  - collapse to the rail (Ctrl+B): the source key turns; hovering the rail open moves it back;
  - pause: only the row's record stops, and a screen reader reads the row as "…, Paused".
- [ ] **Drag a track:** dragging one onto a closed source's name and holding it there shows the
  drop ring with a fill sweeping across, then opens the source, and the track drops onto one of
  its playlists.
- [ ] **Opening a source (Stacked, Atmosphere):**
  - scrolled to the bottom of TIDAL's playlists, clicking Local keeps Local's name where it was
    while everything glides into place; TIDAL's pages fade where they were;
  - Local's pages fade in once the names have nearly arrived, with no drift or blur;
  - moving between two pages of one source glides the highlight; between Home and a source's
    page it fades across.
- [ ] **Arrange sidebar** (the pencil at the end of the rule, or right-click a source's name):
  - drag Local above TIDAL; Settings → Sources shows the same order after Done;
  - Alt+Up/Down moves a source and a page;
  - the eye hides Local from the sidebar but leaves it on;
  - the line moves pages under Show more;
  - Reset brings back every page and source;
  - Esc ends the mode.
- [ ] **Switcher (Track keys):**
  - the keys sit in a recessed track, the open one on a raised plate that slides to the next;
  - the playing source's name rises with the record under it; the others' names rest centred;
  - the arrow keys move between them;
  - a scanning source's words show under the track.
- [ ] **Rail (Ctrl+B):**
  - each source a small key, the open one on the plate, the record under the playing one;
  - pointing at one opens its flyout (with hover panels off);
  - Enter on a key opens the flyout with the focus in it, and Esc returns it.
- [ ] **Studio:** nothing in the block moves (names jump, pages appear in place, the plate and the
  highlight jump, the record stays still).
- [ ] **Light theme and contrast themes:** the track and plate still read; in a Windows contrast
  theme the plate is framed and the record and ring use the highlight colour.
- [ ] **Page enter** (2026-12-16): any page opened from the sidebar fades in with a barely
  visible 3px rise, quicker than before, and its title never looks blurred while it settles. The
  same goes for lists arriving under a header (Albums, Playlists), Home's and an artist's
  shelves, and Now Playing's staggered columns. With reduced motion, pages simply appear.
- [ ] **Hi-Fi Rack:** the library tray follows TIDAL's page order.
