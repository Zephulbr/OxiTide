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

The 2026-12-17 additions (PRs #51 and #52, from the side chat's prototypes) were approved from
dev-app screenshots before each commit; their checks are under "Added 2026-12-17", and the lines
they changed above are updated to match.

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
    (paused too); in the Switcher the key shows the record, turning while playing, and on the
    rail the key's logo takes the accent;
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
  - collapse to the rail (Ctrl+B): the source key's logo colours; hovering the rail open moves
    the record back to the row;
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
  - right-click a playlist → *Pin to top*: it moves first with a pin at the row's end; *Unpin*
    puts it back; the playlist page's "…" menu does the same;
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
- [ ] **Arrange sidebar** (the pencil at the end of the first rule, under Settings; a playlist's
  menu; or right-click a source's name):
  - open the Playlists section's chevron: drag the line down to show them all, and up to just
    under the pins; pin and unpin with each row's pin; drag a pinned row among the pins; Reset puts
    the line back at five and keeps the pins;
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
  - each source a small key, the open one on the plate (the playing one's logo: "Added
    2026-12-17");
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

## Added 2026-12-17: playlist rows, rail logos, depth, Arrange (PRs #51 and #52)

- [ ] **OxiTide playlist rows:** each looks like a TIDAL playlist row, a cover with the name over
  its size:
  - a playlist with four or more different covers among its first entries shows four of them
    2×2, one with fewer its first cover, an empty one the blank tile (as an empty TIDAL playlist);
  - remove a playlist's first track, or move another album's track to the top: its cover follows;
  - a pinned row ends in a quiet pin; playing one puts the record over its cover;
  - Show more under them lines up with TIDAL's.
- [ ] **Rail logos (Ctrl+B):**
  - each source key shows its logo (TIDAL's mark, Local's drive) in place of its name, with the
    same tooltip and flyout;
  - while a source plays, its logo turns the accent and stays put, with no record;
  - a rescan's ring, or the amber dot of an unplugged library drive, sits under the logo, which
    moves up for it;
  - in a Windows contrast theme the playing logo is the highlight colour.
- [ ] **Raised keys and wells:**
  - buttons in Settings and on page toolbars are raised keys lit from above; pressed, one goes
    1px down; primary buttons keep the accent fill;
  - a dropdown's key is raised and sinks while its list is open;
  - text and search fields are a deeper well with a lit lower edge; focus is a thin accent ring
    inside the field, not a glow.
- [ ] **Switches** (Settings):
  - a well with a plate that slides left (off, with an O) and right (the accent, with an I); only
    the plate carries a mark, and the new one shows as the plate arrives;
  - a click, Space or the switch's label toggles it;
  - size: if it reads small beside its text, note it (52 × 28 is the next size up);
  - with reduced motion the marks don't fade; in a contrast theme the well is framed and the
    plate is the highlight colour while on; the Hi-Fi Rack keeps its lamp key.
- [ ] **Sliders** (Settings and the player bar's volume):
  - a well with an accent plate whose end is the handle (a small grip, no separate knob); drag,
    click and the arrow keys move it, and a screen reader reads the value;
  - the equalizer's gains run from the middle, and its vertical bands work the same;
  - while exclusive output holds the volume at 100% its plate is muted;
  - the seek bar is unchanged; in a contrast theme the well is framed and the plate is the
    highlight colour; the Hi-Fi Rack keeps its faders.
- [ ] **Volume glow** (PR #52): hovering the volume, in the player bar and the mini player, brings
  up the accent glow around its well; none while exclusive output holds it at 100%.
- [ ] **Open lists:**
  - a Settings dropdown or a sort menu opens 6px under its key on glass: what is behind it blurs,
    the edge is lit, and the chosen option sits on the plate with even air above and beside it;
  - it fades in with a small drop (rising when it opens upward); with reduced motion it simply
    appears;
  - right-click menus use the same glass;
  - in Studio Black, the Hi-Fi Rack and contrast themes it is a solid sheet.
- [ ] **Playlists in Arrange:** Arrange sidebar lists a "Playlists" section among the sources,
  with its icon, a chevron, the eye and a grip:
  - its chevron opens the pins and the line;
  - drag it, or Alt+Up/Down, above, between or below the sources: after Done, Stacked shows the
    playlists exactly there;
  - in the Switcher and on the rail they show above the sources when first, and under them
    otherwise; back in Stacked they return to their place;
  - the eye hides them and the rail's playlists button; they stay in the add-to-playlist menu
    and in search;
  - Reset shows them again and keeps their place; the pencil stays on the first rule wherever
    they are.
- [ ] **Arrange's (i):**
  - beside "Arrange sidebar", an (i) shows how it works on hover or keyboard focus;
  - a click keeps it open, and a second click, Esc or a click elsewhere closes it; the first Esc
    closes the tip, the next ends Arrange;
  - the sidebar's text doesn't show through the tip.
