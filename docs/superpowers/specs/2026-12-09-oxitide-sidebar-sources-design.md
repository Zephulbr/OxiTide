# The sidebar's sources block (design)

- **Date:** 2026-12-09
- **Status:** agreed with the owner, 2026-12-09, from the side-chat mock
  `sources-stacked-vs-switcher.html` (Stacked and Switcher, one model). Built on `v2/ui-polish`;
  plan `docs/superpowers/plans/2026-12-09-sidebar-sources.md`.
- **Revised 2026-12-10** (owner, from the side-chat mocks `track-vertical.html` and
  `sidebar-motion.html`): the record and work ring replace the lamp (SB-D6), the Switcher and the
  rail become Track keys (SB-D1), and the motion section is new.
- **Revised 2026-12-16** (owner, from the side-chat prototype `record-and-pages.html`): one record
  in the sidebar. A row the sidebar lists holds it instead of its source (SB-D6). The page enter
  outside the sidebar becomes a fade with a 3px rise (DESIGN.md, arrival rules).
- **Revised 2026-12-16, later** (owner, from the side-chat prototype `own-playlists-pins.html`):
  OxiTide playlists get a line and pins (SB-D11), so a long list no longer pushes the sources
  down. Arrange sidebar now covers them too (SB-D7), and storage gains them (SB-D8). Tag health's
  issue count becomes a to-do, apart from sizes, and can be hidden (SB-D12, prototype
  `counts.html`). TIDAL's playlist tree gets a line as well, without pins (SB-D11).
- **Revised 2026-12-17** (owner, from the side-chat prototypes `rows-and-rail.html` and
  `depth-*.html`): OxiTide playlists take TIDAL's playlist row (SB-D11), the rail's keys show
  their sources' logos (SB-D1), and the playlists become a section of Arrange that can sit
  anywhere among the sources (SB-D7, SB-D8, SB-D9).
- **Amends:** V2-D11 in `2026-10-17-oxitide-v2-modular-sources-design.md`. The sidebar still
  groups pages by source, OxiTide playlists still have their own section, and TIDAL's playlists
  stay under TIDAL. What changes is how the groups are shown and arranged. "Sidebar order and
  visibility per source" now lives in the sidebar's Arrange mode. The order is still `[sources]`
  order, which Settings → Sources also sets.
- **Replaces:** the My Collection edit mode (`2026-11-07-oxitide-customizable-collection-design.md`).
  TIDAL's page arrangement carries on as TIDAL's pages here.

## Problem

The 2.0 sidebar stacked every source's group in full, one after another. TIDAL's playlist tree is
unbounded, so it pushed later sources off screen. The groups' headers read as settings headings
over tiled icons. Rejected options:
- in-page source tabs (pages within pages);
- a separated pages / playlists split;
- a pinned list.

## Decisions

- **SB-D1: one model, two presentations.** The sources block is one ordered list of sources, with
  one selected. It shows in one of two ways:
  - **Stacked (the default):** each source is a row with its name in small caps. An expanded
    source shows its pages, then its own playlists, under its name; a collapsed source is one
    row. Each expands on its own (SB-D4, revised 2026-12-16). On hover and keyboard focus a
    chevron at the row's end (after its state words) shows that the name opens: right while
    closed, turning down while open (owner, 2026-12-16, side chat #7). The Switcher's keys and the
    rail have none.
  - **Switcher (Track keys, 2026-12-10):** the sources are equal keys in one recessed track, and
    the open source sits on a raised plate that slides from key to key. Each name rests at its
    key's middle; when the key has something in its marker slot (SB-D6), the name moves up and
    the marker sits under it. The open source's pages sit under the track.

  Both fold to the rail: the same Track keys, small and in one column, the open source on the
  plate (owner, 2026-12-10; it was a lamp over the name). Pointing at a source opens a flyout of
  its pages, with the hover-intent timings (140 ms in, 260 ms out). A click opens the flyout too,
  and from the keyboard the flyout takes the focus. While hover panels are on, the rail peeks
  open instead. *Revised 2026-12-17 (owner, `rows-and-rail.html` option A):* a rail key shows its
  source's logo in place of the name. Playing colours the logo; the work ring and the dots sit
  centred under it (the logo moves up for them), never in its place, since the logo is all that
  names the source there.

- **SB-D2: shared pages on top, each source's pages under it.**
  - **Top of the sidebar:** back and forward beside the wordmark (revised 2026-12-16, side chat
    #5: they had a row of their own), then Home, Explore, History and Settings, shared by every
    source. The owner chose this (variant A) over moving Settings to a footer pinned at the
    bottom (variant B), after screenshots of both in the real app: the lines keep the sidebar
    short, and the footer cost scroll room on small windows and left the gear alone at the
    rail's bottom.
    - Home is the combined Home, so it shows whatever sources are on. It used to hide with TIDAL.
    - Explore holds every source's search.
  - **TIDAL's pages:** Feed, then My Collection's pages. Feed was a top item that hid with TIDAL.
  - **Local's pages:** Albums, Artists, Tracks, Folders and Tag health. While Local needs setup,
    the one *Set up Local* entry replaces them.
  - **A source kind with no pages yet** (Jellyfin, until it lands) is not listed.

- **SB-D3: the Switcher wraps.** When the keys do not fit the sidebar's width, they wrap to a second
  row (owner, 2026-12-09). This is pure CSS: no key is hidden behind a "More" key.

- **SB-D4: one source open, following the page.** Clicking a source's name or key opens it. The
  open source also follows the route: opening a Local album from Home opens Local. The open
  source is remembered. A hidden source never opens.
  - **Stacked expands each source on its own (owner, 2026-12-16; this replaces "one open" in
    Stacked).** Clicking a source's name expands or collapses that source only, so both can be
    open, or none. Moving to a source's page, or a drag resting on its name, expands it beside
    the others. The set is stored as `expanded` (null until the first toggle, when the selected
    source is the expanded one). The Switcher and the rail keep one selected source (`open`) on
    the plate, and selecting there leaves Stacked's set alone.

- **SB-D5: dragging a track opens a source.** A drag that rests on a closed source's name or key
  for 600 ms opens it (the playlist folders' spring), so its playlists become drop targets.
  This goes through `lib/dragDrop.svelte.ts` (`dragDrop.springing`). During the dwell the name
  shows the drop ring and wash, and in Atmosphere a 20% accent fill sweeps across it from left to
  right over the 600 ms.

- **SB-D6: the marker slot (revised 2026-12-10; it was a lamp).** Each source has a marker slot
  where the lamp was: the 20px icon column in Stacked and the flyout's head, under the name in a
  Track key. What it shows:
  - **playing** while the current track comes from that source, paused too, and no row the
    sidebar lists holds the record (below). Where the slot has the source's icon (Stacked, the
    flyout, Arrange) the icon takes the accent and stays put (owner, 2026-12-16: the record
    hiding the icon made the source harder to find at a glance). In a Track key it is the record
    (`NowPlayingMark`, 16px): it turns while playback runs, eases to a stop on pause, and stays
    still without ambient motion, as on OxiTide playlist rows;
  - **a work ring** (13px, a ~2px stroke that fills clockwise with the progress) while the source
    works (a scan, indexing, analysis); a steady part-fill while the work's size is not known;
  - **a flat 6px `--warning` dot** when the source needs the user (signed out, offline, a drive
    away, needs setup);
  - **a flat 6px `--danger` dot** when it failed;
  - **at rest, the source's icon** (TIDAL's mark, a hard drive for Local) in Stacked, the
    flyout's head and Arrange; nothing in a Track key (owner, 2026-12-16: the rows looked bare
    without it). The ring and the dots take the icon's place; playing colours it.

  Only one shows, by this precedence: needs-the-user or failed, then playing, then work. A source
  that plays while it scans shows the record, and its words still say "Scanning 42%". The sidebar
  carries no source colours any more (the `--source-*` lamps are gone) and nothing glows (AR-1).
  - **One record in the sidebar (2026-12-16).** Playing a playlist used to turn two records: one
    on its row, one on its source. Now the record sits on the row the queue was started from when
    the sidebar lists that row, and on the source otherwise. A row counts as listed when the
    sidebar is not the rail (a hover-peek counts as open) and:
    - it is an OxiTide playlist (that list always shows); or
    - it is a TIDAL playlist, TIDAL is expanded (Stacked) or selected (Switcher), and the tree
      draws the row: at the root or inside folders that are all expanded, and not filtered out.

    A row scrolled out of view still counts, so the record never moves while scrolling. While a
    row holds it, the source's slot falls through to its next state (its plain icon, the ring or
    a dot) and its words are unchanged; in the Switcher its name glides back to the key's middle.
    Expanding or selecting TIDAL hands the mark from TIDAL's name or key to the row, and
    collapsing it or selecting another source hands it back, through the marker's own motion. In the rail the source key always
    holds it, since no rows are listed there. A source never keeps a still record beside a
    playing row: a still record means paused. `Sidebar.svelte` decides it (`rowHoldsRecord`) and
    passes SourceNav no `nowSource` then, so `sourceStatus`'s precedence is unchanged.
  - **Words:** a source's state words ("Scanning 42%", "Offline") stay at the row's end in
    Stacked, on a line under the keys in the Switcher, and in the flyout's head. Each source's
    accessible name carries its state ("TIDAL, Playing", "TIDAL, Paused", "Local, Scanning 42%").
  - **Replaces the chip:** the marker takes over from the sidebar's state chip. Settings → Sources
    keeps the chip.
  - **One component:** the look lives in `SourceMarker.svelte`; `lib/sourceStatus.ts` decides
    what it shows.

- **SB-D7: Arrange sidebar.** There is one arrange mode for OxiTide playlists and the sources
  block (revised 2026-12-16: it covered the sources only).
  - **Ways in:** the pencil at the end of the rule above OxiTide playlists (shown while the
    pointer is over the sidebar, or on focus), right-clicking a source's name, or "Arrange
    sidebar" in an OxiTide playlist row's menu. The rule above the sources is plain.
  - **The bar** (the mode's name, Reset, Done) sits where the pencil was, above the playlists.
  - **OxiTide playlists** arrange in place, under their heading (which loses its new-playlist and
    import buttons): a hint, then every playlist with the line among them (SB-D11). Below them
    come the plain rule, the view choice, the sources' hint and the sources.
    *Revised 2026-12-17 (owner, `depth-and-arrange.html`, `depth-round-two.html`):* they are a
    section in the sources' list, with the sources' controls: a "Playlists" row (`list-music`;
    "OxiTide playlists" as its label and tooltip), a chevron that opens their pins and line, the
    eye and a grip. Drag or Alt+Up/Down moves it anywhere among the sources. The eye hides them at
    rest (they stay in the add-to-playlist menu and search). The pencil sits on the first rule
    under the shared pages, whatever comes under it. Section rows are raised keys. The two hint
    lines become one sentence in an (i) tip beside the bar's title (opens on hover and focus, a
    click keeps it; Esc or a click elsewhere closes it), which the rows are described by.
  - **Sources:** drag a source, or press Alt+Up/Down, to move it. This writes `[sources]` order
    through `set_source_order`, as Settings → Sources' arrows do. The move shows at once and
    goes back if the backend refuses it.
  - **Hiding:** the eye hides a source from the sidebar. Hiding does not turn the source off.
  - **Pages:** opening a source in the mode arranges its pages with the line, as My Collection's
    edit mode did. Pages under the line go under *Show more*.
  - **View:** the mode holds the choice "Show sources: Stacked | Switcher".
  - **TIDAL's tree:** opening TIDAL also shows its playlists' line among the tree's top-level
    entries (SB-D11).
  - **Reset:** puts every source's pages back, puts the playlists' and TIDAL tree's lines back at
    five, and shows
    every source. It keeps the order, the view, the open source, each Show more state and the pins
    (owner, 2026-12-16: pins are mostly set outside Arrange, and one button should not clear them
    all).
  - **Ending it:** Done or Esc, from anywhere in the mode. Back and forward disable and the
    shared pages rest (dimmed, inert) while arranging. The rail has no arrange mode.

- **SB-D8: storage.** The view, the hidden sources, the open source, each source's pages,
  OxiTide playlists' `own: { split, more, pinned }`, TIDAL's tree's `trees` (SB-D11) and
  `issueCount` (SB-D12) live in localStorage
  `oxitide.sidebar-layout` (owner, 2026-12-09), beside where the collection layout lived.
  - **Normalized on read** like the rest: `split` an integer of 0 or more (else 5), `pinned`
    distinct strings.
  - **Pins of deleted playlists** are skipped when the sidebar reads them against the list, and
    never pruned from storage then: before the list loads every pin would look stale, and a slow
    first load would wipe them all. Deleting a playlist from its page unpins it.
  - **Migration:** on the first load the old `oxitide.collection-layout` becomes TIDAL's pages.
    Feed goes first, above the line, and the collection keeps its order, line and Show more state.
    The old key is left in place.
  - **Order:** the sources' order stays in config. The playlists' place among them is `ownAt`
    (how many of Arrange's sources, hidden ones included, come before them; 0 by default) and
    their eye `ownHidden`, both here (2026-12-17). Reset shows them again and keeps the place.

- **SB-D9: playlists.** *OxiTide playlists* (cross-source) sit fixed above the sources block,
  showing as many as their line keeps (SB-D11). TIDAL's playlist tree sits inside TIDAL's section,
  after its pages (V2-D11). In the rail they are the one OxiTide playlists menu button (pinned
  playlists first), and TIDAL's tree is not shown. *Revised 2026-12-17 (owner):* they are a
  section that can sit above, between or below the sources (SB-D7). Stacked shows them exactly
  there. The Switcher and the rail take the first source's place, so the playlists show above them
  only when first, and under them otherwise; only the display changes, the place is kept.

- **SB-D10: the Rack keeps its shell.** Its library tray follows the order of TIDAL's pages.
  Feed is skipped, since it has its own selector key. The Rack looks the same as before.

- **SB-D11: OxiTide playlists' line and pins (owner, 2026-12-16).** A long list of OxiTide
  playlists pushed the sources down. They now show up to a line, as a source's pages do.
  - **Order:** pinned playlists first, in pin order, then the rest in the backend's order (most
    recently changed first). TIDAL's tree keeps its own sort and folders.
  - **The line** holds a number, not a place: the first `max(split, pins)` rows show (at most the
    whole list), five by default. Pins count toward it and always show; pinning does not change
    the stored `split`. With more pins than `split`, the line sits right under the pins, and
    unpinning puts it back at `split`.
  - **Show more / Show less** sits under the rows, in a source's pages' style, and counts what it
    holds while collapsed. Its state is stored. A dragged track resting on it for 600 ms opens it,
    as on a closed source (SB-D5), so every playlist stays a drop target.
  - **Kept listed:** the playlist played from, and the one open as the page, stay listed in their
    place while the line would hide them. SB-D6's one record relies on this: an OxiTide playlist
    always has a row.
  - **A pinned row** shows a pin where the list icon was; the record still takes that place while
    the queue was started from it. *Revised 2026-12-17 (owner, side-chat prototype
    `rows-and-rail.html`):* OxiTide playlists take TIDAL's playlist row, so the two lists look
    alike: a cover (the entries' mosaic, from up to four covers the list read carries) over which
    the record sits, the name over its size. The pin moves to the row's end, a quiet mark on
    pinned rows only. Rows grow from 34px to 54px; the line's default stays at five.
  - **Pinning:** a row's menu (right-click: Open, Pin to top or Unpin, then Arrange sidebar), the
    playlist page's "…" menu, or the pin toggle on each row in Arrange.
  - **In Arrange:** each row has its pin toggle (pressed while pinned), its name, the record if
    played from, and a grip while pinned (no counts). Unpinned rows keep recency's order and do
    not drag; their pin is faint. Pinned rows drag (or Alt+Up/Down) among the pins only, which
    writes the pin order. The line is the pages' "Hidden below" row, with the same keys and
    announcements; it moves from just under the last pin to the bottom (show all), and its index
    is the new `split`. Rows under it are dimmed.
  - **TIDAL's playlist tree gets a line too, without pins** (owner, 2026-12-16). Folders and the
    sort already order it, pins would override the chosen sort, and they would exist only in
    OxiTide.
    - The line cuts the tree's **top-level entries** as sorted and filtered; a folder counts as
      one. Five show by default: the tree's rows are taller (44px covers), so five already took
      about the height of nine of OxiTide's rows (before those took the same row, 2026-12-17).
    - **Kept listed past it:** the playlist played from, or the top-level folder holding it (among
      the folders loaded), the playlist open as the page, and the folder open as the page. SB-D6
      still holds: a playlist inside a closed folder hands the record to TIDAL's name or key, and
      once the folder opens its row takes it.
    - **Show more** under the tree, in the pages' style; its count is a size (SB-D12), and a
      dragged track resting on it opens it.
    - **In Arrange,** the line sits under TIDAL's pages, among the tree's top-level entries (which
      do not move). Reset puts it back at five and keeps Show more.
    - Stored as `trees: { [sourceKey]: { split, more } }` in `oxitide.sidebar-layout`.

- **SB-D12: sizes and to-dos (owner, 2026-12-16, prototype `counts.html`, option 1).** A size
  ("Test 5": five tracks; Show more's hidden playlists) and a to-do (Tag health's issues) looked the
  same. Sizes stay as built. A to-do gets SourceMarker's 6px warning dot before it and its number
  at full strength, and shows nothing at 0.
  - **Under the line:** while Tag health sits under its source's line, its dot and number move
    onto that Show more, whose accessible name then carries them (`nav.showMoreIssues`: "Show
    more, Tag health: 3 issues"). Opened, Tag health carries them again.
  - **A closed source shows none:** a dot on a source's name already means it needs setup or is
    offline (SB-D6), and tag problems do not borrow it. The rail's flyout lists every page, so Tag
    health keeps its own there.
  - **Hiding it:** right-clicking Tag health (in the sidebar or the flyout) offers *Hide the issue
    count* / *Show the issue count*, and a switch under Tag health on Local's Settings card does
    the same. Hidden, the sidebar shows no dot and no number anywhere (Show more included) and the
    entry's name is plain "Tag health"; the Settings card keeps its count. It is stored as
    `issueCount` in `oxitide.sidebar-layout` (UI-only, like the rest of the sidebar's choices;
    Reset keeps it).

## Motion

Revised 2026-12-10. DESIGN.md §2.3 allows transform and opacity only, so nothing animates its
height. All of it is Atmosphere's (`appearance.navMotion`): Studio and reduced motion change
everything at once. It lives in `lib/navMotion.ts`.
- **Opening a source in Stacked:**
  - **The names glide.** Every source block that stays glides from its old place to its new one
    (FLIP) over 180 ms + min(140 ms, distance / 4), `--ease-in-out`. Each block moves as a unit,
    so an opened source's pages travel with its name.
  - **The opened name keeps its screen position** whenever the list can still scroll that far
    (the scroll position is moved by its shift; the browser's scroll anchoring is off there). This
    holds without motion too.
  - **When the scroll position changes anyway** (the list got shorter once TIDAL's tree closed),
    the whole scroll content glides by that change over the same time, and each block adds its own
    move, so the shared pages never stand still while the names fly over them.
  - **The old pages** leave a fading, inert copy exactly where they were seen, in an overlay above
    the scroll area (so it never adds to the scroll height): opacity over 110 ms, `--ease-exit`.
  - **The new pages fade in where they will stay,** as one block: opacity only, 180 ms ease-out,
    starting when the names are 55% through their glide (40 ms when nothing moves). Nothing drifts
    while it fades (the earlier 6px drop-in read as blurry) and nothing is staggered.
- **The Switcher and the rail:** the plate slides from the old key to the new one (transform only,
  `--dur-view`, `--ease-in-out`; the first placement is instant). In the Switcher the old and new
  pages cross-fade in place, as in Stacked.
- **Stacked's chevron** turns 90° over `--dur-state` as its source opens or closes (transform
  only).
- **The push:** a name moves up 9px (a rail key's logo 6px, for a ring or a dot only) over 260 ms ease-in-out when its key gets a
  marker; the marker fades in over 150 ms while it rises 5px from 0.8 scale, 80 ms late, so the
  name moves first. A leaving marker fades out over 150 ms while the name returns.
- **The work ring** moves on with the progress (a registered number, 400 ms linear).
- **The page highlight:** inside one group (the shared pages, or a source's pages), the current
  page's 12% accent pill glides to the new row (180 ms ease-in-out). Between groups it fades out in
  one and in at the other (130 ms).
- **Arrange mode:** the rows slide with the drag, as before.

## Accessibility

- **Stacked:** each source name is a disclosure button (`aria-expanded`, `aria-controls` on the
  open one).
- **Switcher:** a tab list (`role="tablist"`). The arrow keys, Home and End move between the
  keys, and the open key controls the tab panel.
- **Rail:** each source is a button with `aria-haspopup="menu"`. Its flyout is a menu: the arrows
  move, Esc closes and returns the focus, and Tab leaves it.
- **Names:** a source's accessible name is its name, plus its state while it has one
  (`nav.sourceWithStatus`), "Playing" or "Paused" while its record shows. The marker slot itself
  is hidden from assistive tech. A playlist row holding the record says it in its own name
  (`nav.playlistWithStatus`: "Late Night, Playing").
- **Arrange mode:** announces each move in a live region. The view choice is a radio pair. A
  playlist's pin is a toggle button (`aria-pressed`, named "Pin Road trip to the top" or "Unpin
  Road trip", as the output devices' pins are).
- **OxiTide playlists' Show more:** collapsed, its name carries the count ("Show more, 2
  playlists hidden", `nav.own.showMore`); it is described by the section's heading.
- **Forced colours:** the record and the ring draw in `Highlight`, the dots in `CanvasText`, the
  plate is framed in `Highlight` and the track in `GrayText`.

## Open

- **Jellyfin (2.x):** it gets its page catalog in `lib/sidebarPages.ts` when it lands. With a
  fourth source the Track keys' names get about 54px each, so the track wraps (SB-D3).
