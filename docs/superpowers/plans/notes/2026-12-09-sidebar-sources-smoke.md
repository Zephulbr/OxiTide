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
- [ ] **Following the page (Stacked):**
  - opening a Local album from Home expands Local (TIDAL stays as it was);
  - opening a TIDAL album expands TIDAL.
- [ ] **Home and Explore** stay with TIDAL turned off in Settings → Sources.
- [ ] **Icons and expanding** (2026-12-16):
  - TIDAL's mark and Local's drive sit before their names in Stacked, the rail flyout and
    Arrange; the playing source's icon turns the accent colour and stays (paused too); a ring
    or dot takes its place;
  - clicking a source's name expands or collapses only that source: both can be open, or none;
    opening one of a source's pages expands it beside the other.
- [ ] **Markers** (2026-12-10):
  - TIDAL's icon is coloured while a TIDAL track plays, and Local's while a local one plays
    (paused too); in the Switcher and the rail the key shows the record, turning while playing;
  - a rescan fills Local's ring, with "Scanning n%" at the row's end; while a local track plays
    the coloured icon shows instead and the words still count;
  - unplugging a library drive shows the amber dot and "Drive not connected";
  - a source at rest shows only its icon.
- [ ] **One record** (2026-12-16):
  - play a TIDAL playlist from its sidebar row with TIDAL expanded: only the row's record turns,
    and TIDAL's icon stays uncoloured (in the Switcher its name sits in the key's middle);
  - collapse TIDAL (or select Local in the Switcher): TIDAL's icon colours (the key shows the
    record); expand it again: back to the row;
  - close the playlist's folder, or set the tree's filter so it hides the row: TIDAL's icon
    colours; scrolling the row out of view leaves the record on the row;
  - play an OxiTide playlist: only its row turns, whatever source is open;
  - collapse to the rail (Ctrl+B): the source key turns; hovering the rail open moves it back;
  - pause: only the row's record stops, and a screen reader reads the row as "…, Paused".
- [ ] **Drag a track:** dragging one onto a closed source's name and holding it there shows the
  drop ring with a fill sweeping across, then opens the source, and the track drops onto one of
  its playlists.
- [ ] **Opening a source (Stacked, Atmosphere):**
  - scrolled to the bottom of TIDAL's playlists, collapsing TIDAL keeps TIDAL's name where it was
    while everything glides into place; TIDAL's pages fade where they were;
  - expanding Local: its pages fade in once the names have nearly arrived, with no drift or blur;
  - moving between two pages of one source glides the highlight; between Home and a source's
    page it fades across.
- [ ] **OxiTide playlists' line and pins** (2026-12-16):
  - with more than five playlists, five show and Show more counts the rest; Show more / Show less
    is remembered after a restart;
  - right-click a playlist → *Pin to top*: it moves first with a pin icon; *Unpin* puts it back;
    the playlist page's "…" menu does the same;
  - playing a playlist under Show more, or opening one, keeps its row listed (with the record);
  - dragging a track onto Show more and holding opens it, and the track drops onto a playlist;
  - in the rail, the playlists menu lists pinned ones first.
- [ ] **Choice controls and tabs** (2026-12-16): Settings → Appearance's Theme and Mode, History's
  Time | Plays, the playlist picker's Keep one | Add both and Arrange's Stacked | Switcher all
  show the recessed track with the accent-washed plate, which slides to a new choice; Tab reaches
  the chosen option and the arrows choose; History's and an artist's tabs slide their underline;
  in the Hi-Fi Rack the choices are still light-bar keys with no plate.
- [ ] **Top row** (2026-12-16): back and forward sit between the wordmark and the collapse
  button, with their tooltips and Alt+←/→; no separate row under the wordmark; in the rail only
  the collapse button shows over the logo.
- [ ] **Chevron** (2026-12-16): in Stacked, pointing at a source's name (or tabbing to it) shows a
  chevron at the row's end, right while closed; opening the source turns it down.
- [ ] **TIDAL's playlists' line** (2026-12-16): five top-level entries show (MISC counts as one),
  Show more counts the rest; play a playlist from under Show more and it stays listed; drag a
  track onto Show more and hold it to open it; in Arrange, open TIDAL and move the tree's line;
  Reset puts it back at five.
- [ ] **Tag health's count** (2026-12-16): with tag issues, Tag health shows an amber dot and a
  bold number (track counts stay muted); move Tag health under Local's line in Arrange and the
  dot and number sit on Show more; collapse Local and nothing shows; right-click Tag health →
  *Hide the issue count* hides it everywhere (Settings → Sources → Local's switch follows), and
  Settings' card still gives the count.
- [ ] **Arrange sidebar** (the pencil at the end of the rule above OxiTide playlists, a playlist's
  menu, or right-click a source's name):
  - the bar sits above the playlists; drag the line down to show them all, and up to just under
    the pins; pin and unpin with each row's pin; drag a pinned row among the pins; Reset puts the
    line back at five and keeps the pins;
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
