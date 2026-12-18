# Sidebar sources block: owner smoke

**Status:** passed 2026-12-18: the owner passed the smoke as a whole, every check ticked, the
last ones after installing OxiTide Preview 2.0.0-3 (a local build of `release/2.x` at `0419dbff`,
with PRs #55–#57).

Built on `v2/ui-polish` and checked in the dev app (Atmosphere):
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

The 2026-12-18 additions (PRs #55, #56 and #57) were approved from HTML before/after mocks before
each commit, then ticked by the owner the same day. Their checks are under "Added 2026-12-18", and
the lines #55 made wrong above (the Switcher's record, one record, the row's pin and record) are
updated to match.

Spec `../../specs/2026-12-09-oxitide-sidebar-sources-design.md`, plan
`../2026-12-09-sidebar-sources.md`.

## Checklist

- [x] **Migration:** your old My Collection order and line show as TIDAL's pages, with Feed first,
  and Show more works.
- [x] **Following the page (Stacked):**
  - opening a Local album from Home expands Local (TIDAL stays as it was);
  - opening a TIDAL album expands TIDAL.
- [x] **Home and Explore** stay with TIDAL turned off in Settings → Sources.
- [x] **Icons and expanding** (2026-12-16):
  - TIDAL's mark and Local's drive sit before their names in Stacked, the rail flyout and
    Arrange; the playing source's icon turns the accent colour and stays (paused too); a ring
    or dot takes its place;
  - clicking a source's name expands or collapses only that source: both can be open, or none;
    opening one of a source's pages expands it beside the other.
- [x] **Markers** (2026-12-10):
  - TIDAL's icon is coloured while a TIDAL track plays, and Local's while a local one plays
    (paused too); in the Switcher the key's logo (or its name, in Name) takes the accent, and on
    the rail the key's logo does;
  - a rescan fills Local's ring, with "Scanning n%" at the row's end; while a local track plays
    the coloured icon shows instead and the words still count;
  - unplugging a library drive shows the amber dot and "Drive not connected";
  - a source at rest shows only its icon.
- [x] **One record** (2026-12-16; 2026-12-18, PR #55: a coloured logo is no record):
  - play a TIDAL playlist from its sidebar row with TIDAL expanded: the record turns at the row's
    end, and TIDAL's icon stays coloured (in the Switcher, TIDAL's key too);
  - collapse TIDAL (or select Local in the Switcher): the row and its record go, TIDAL's icon
    stays coloured; expand it again: the row's record is back;
  - close the playlist's folder, or set the tree's filter so it hides the row: no record shows,
    TIDAL's icon stays coloured; scrolling the row out of view leaves the record on the row;
  - play an OxiTide playlist: its row's record turns, whatever source is open, and the playing
    source's icon stays coloured;
  - collapse to the rail (Ctrl+B): the source key's logo stays coloured; hovering the rail open
    shows the row's record again;
  - pause: the row's record stops, and a screen reader reads the row and the source as
    "…, Paused".
- [x] **Drag a track:** dragging one onto a closed source's name and holding it there shows the
  drop ring with a fill sweeping across, then opens the source, and the track drops onto one of
  its playlists.
- [x] **Opening a source (Stacked, Atmosphere):**
  - scrolled to the bottom of TIDAL's playlists, collapsing TIDAL keeps TIDAL's name where it was
    while everything glides into place; TIDAL's pages fade where they were;
  - expanding Local: its pages fade in once the names have nearly arrived, with no drift or blur;
  - moving between two pages of one source glides the highlight; between Home and a source's
    page it fades across.
- [x] **OxiTide playlists' line and pins** (2026-12-16):
  - with more than five playlists, five show and Show more counts the rest; Show more / Show less
    is remembered after a restart;
  - right-click a playlist → *Pin to top*: it moves first, with a pin at the row's end while you
    point at it; *Unpin* puts it back; the playlist page's "…" menu does the same;
  - playing a playlist under Show more, or opening one, keeps its row listed (with the record);
  - dragging a track onto Show more and holding opens it, and the track drops onto a playlist;
  - in the rail, the playlists menu lists pinned ones first.
- [x] **Choice controls and tabs** (2026-12-16): Settings → Appearance's Theme and Mode, History's
  Time | Plays, the playlist picker's Keep one | Add both and Arrange's Stacked | Switcher all
  show the recessed track with the accent-washed plate, which slides to a new choice; Tab reaches
  the chosen option and the arrows choose; History's and an artist's tabs slide their underline;
  in the Hi-Fi Rack the choices are still light-bar keys with no plate.
- [x] **Top row** (2026-12-16): back and forward sit between the wordmark and the collapse
  button, with their tooltips and Alt+←/→; no separate row under the wordmark; in the rail only
  the collapse button shows over the logo.
- [x] **Chevron** (2026-12-16): in Stacked, pointing at a source's name (or tabbing to it) shows a
  chevron at the row's end, right while closed; opening the source turns it down.
- [x] **TIDAL's playlists' line** (2026-12-16): five top-level entries show (MISC counts as one),
  Show more counts the rest; play a playlist from under Show more and it stays listed; drag a
  track onto Show more and hold it to open it; in Arrange, open TIDAL and move the tree's line;
  Reset puts it back at five.
- [x] **Tag health's count** (2026-12-16): with tag issues, Tag health shows an amber dot and a
  bold number (track counts stay muted); move Tag health under Local's line in Arrange and the
  dot and number sit on Show more; collapse Local and nothing shows; right-click Tag health →
  *Hide the issue count* hides it everywhere (Settings → Sources → Local's switch follows), and
  Settings' card still gives the count.
- [x] **Arrange sidebar** (the pencil at the end of the first rule, under Settings; a playlist's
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
- [x] **Switcher (Track keys):**
  - the keys sit in a recessed track, the open one on a raised plate that slides to the next;
  - each key shows its source's name over its logo (Arrange's "Keys show": "Added 2026-12-18");
    the playing source's logo takes the accent, with no record;
  - the arrow keys move between them;
  - a scanning source's words show under the track.
- [x] **Rail (Ctrl+B):**
  - each source a small key, the open one on the plate (the playing one's logo: "Added
    2026-12-17");
  - pointing at one opens its flyout (with hover panels off);
  - Enter on a key opens the flyout with the focus in it, and Esc returns it.
- [x] **Studio:** nothing in the block moves (names jump, pages appear in place, the plate and the
  highlight jump, the record stays still).
- [x] **Light theme and contrast themes:** the track and plate still read; in a Windows contrast
  theme the plate is framed and the record and ring use the highlight colour.
- [x] **Page enter** (2026-12-16): any page opened from the sidebar fades in with a barely
  visible 3px rise, quicker than before, and its title never looks blurred while it settles. The
  same goes for lists arriving under a header (Albums, Playlists), Home's and an artist's
  shelves, and Now Playing's staggered columns. With reduced motion, pages simply appear.
- [x] **Hi-Fi Rack:** the library tray follows TIDAL's page order.

## Added 2026-12-17: playlist rows, rail logos, depth, Arrange (PRs #51 and #52)

- [x] **OxiTide playlist rows:** each looks like a TIDAL playlist row, a cover with the name over
  its size:
  - a playlist with four or more different covers among its first entries shows four of them
    2×2, one with fewer its first cover, an empty one the blank tile (as an empty TIDAL playlist);
  - remove a playlist's first track, or move another album's track to the top: its cover follows;
  - a pinned row ends in a quiet pin while you point at it; playing one puts the record at the
    row's end ("Added 2026-12-18");
  - Show more under them lines up with TIDAL's.
- [x] **Rail logos (Ctrl+B):**
  - each source key shows its logo (TIDAL's mark, Local's drive) in place of its name, with the
    same tooltip and flyout;
  - while a source plays, its logo turns the accent and stays put, with no record;
  - a rescan's ring, or the amber dot of an unplugged library drive, sits under the logo, which
    moves up for it;
  - in a Windows contrast theme the playing logo is the highlight colour.
- [x] **Raised keys and wells:**
  - buttons in Settings and on page toolbars are raised keys lit from above; pressed, one goes
    1px down; primary buttons keep the accent fill;
  - a dropdown's key is raised and sinks while its list is open;
  - text and search fields are a deeper well with a lit lower edge; focus is a thin accent ring
    inside the field, not a glow.
- [x] **Switches** (Settings):
  - a well with a plate that slides left (off, with an O) and right (the accent, with an I); only
    the plate carries a mark, and the new one shows as the plate arrives;
  - a click, Space or the switch's label toggles it;
  - size: if it reads small beside its text, note it (52 × 28 is the next size up);
  - with reduced motion the marks don't fade; in a contrast theme the well is framed and the
    plate is the highlight colour while on; the Hi-Fi Rack keeps its lamp key.
- [x] **Sliders** (Settings and the player bar's volume):
  - a well with an accent plate whose end is the handle (a small grip, no separate knob); drag,
    click and the arrow keys move it, and a screen reader reads the value;
  - the equalizer's gains run from the middle, and its vertical bands work the same;
  - while exclusive output holds the volume at 100% its plate is muted;
  - the seek bar is unchanged; in a contrast theme the well is framed and the plate is the
    highlight colour; the Hi-Fi Rack keeps its faders.
- [x] **Volume glow** (PR #52): hovering the volume, in the player bar and the mini player, brings
  up the accent glow around its well; none while exclusive output holds it at 100%.
- [x] **Open lists:**
  - a Settings dropdown or a sort menu opens 6px under its key on glass: what is behind it blurs,
    the edge is lit, and the chosen option sits on the plate with even air above and beside it;
  - it fades in with a small drop (rising when it opens upward); with reduced motion it simply
    appears;
  - right-click menus use the same glass;
  - in Studio Black, the Hi-Fi Rack and contrast themes it is a solid sheet.
- [x] **Playlists in Arrange:** Arrange sidebar lists a "Playlists" section among the sources,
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
- [x] **Arrange's (i):**
  - beside "Arrange sidebar", an (i) shows how it works on hover or keyboard focus;
  - a click keeps it open, and a second click, Esc or a click elsewhere closes it; the first Esc
    closes the tip, the next ends Arrange;
  - the sidebar's text doesn't show through the tip.

## Added 2026-12-18: sidebar polish, search fields, dialog fields and keys (PRs #55, #56 and #57)

- [x] **Under the wordmark** (#55): about 22px of air between the top row and Home; collapsing to
  the rail and opening it again moves nothing up or down.
- [x] **Playlist rows** (#55, OxiTide's and TIDAL's):
  - each cover sits as far from the row's top and bottom as from its side (rows a little taller);
  - a cover with art looks seated (a lit top edge, a soft shadow); an empty playlist's cover is a
    sunken well; a folder's icon has neither;
  - the playlist played from shows its record at the row's end, after the pin, with no dark layer
    over the cover; on the rail the record stays over the cover;
  - a pinned row's pin shows only while you point at the row or tab to it, and the name doesn't
    move when it appears.
- [x] **Switcher keys** (#55; pick the Switcher in Arrange):
  - "Keys show" appears under "Show sources" only while the Switcher is picked; both picks have
    the accent line on their left, their label above and roomier options;
  - Both (the default): the name rests just over the logo, in the taller keys; Logo or Name alone
    makes the keys shorter;
  - the playing source's logo (or its name, in Name) takes the accent; a rescan's ring or an
    unplugged drive's dot sits just after it; no record in the keys;
  - the choice survives a restart and Reset, and going back to Stacked and then the Switcher.
- [x] **Search bars** (#56):
  - Home's and Explore's search are dark recessed fields with a lit lower edge; focused, a thin
    ring in the picked source's colour (muted on All) and the light behind rises; no glow, and no
    drop shadow under Home's;
  - Explore's field and its tabs underneath read as one shape, with no line across the join;
  - the picked tab (Explore) and pill (Home) sit on a raised plate washed with the source's
    colour, plain on All, and it slides or opens to a new pick;
  - a playlist page's search button widens into the same field when clicked;
  - a Settings dropdown with a search row (the language list) shows a small field at the top.
- [x] **No double border** (#56): focus any field (a track filter, a page filter, Settings' search
  or a text field): one thin ring inside it, no second outline around it. In a Windows contrast
  theme a highlight-coloured outline shows inside the field instead.
- [x] **Dialog fields** (#57): the rename and new folder dialogs, the add-to-playlist picker's New
  playlist (name and description), a device's nickname, the TIDAL sign-in's paste box, the sleep
  timer's minutes and the tag editor all show the recessed field with the thin focus ring; in the
  tag editor the artists and genres box is one field round its chips, and a field with a problem
  keeps a red edge.
- [x] **Darker keys** (#57):
  - grey buttons (Settings and page toolbars, dropdown keys, Arrange's source rows) are darker,
    carried by their lit top edge and shadow; chosen options (the switches' plates, a list's
    chosen option, an on/off switch's knob) stay brighter;
  - on album, playlist, mix and radio pages, Play (accent) and Shuffle are raised keys that press
    1px down, and the closed search button matches Shuffle;
  - on an artist page, Shuffle and the heart stay readable over bright artwork;
  - the light theme's keys stay white, Studio Black's keep their lift, and the Hi-Fi Rack keeps
    its light-bar keys.
