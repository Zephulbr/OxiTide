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
    row. Each expands on its own (SB-D4, revised 2026-12-16).
  - **Switcher (Track keys, 2026-12-10):** the sources are equal keys in one recessed track, and
    the open source sits on a raised plate that slides from key to key. Each name rests at its
    key's middle; when the key has something in its marker slot (SB-D6), the name moves up and
    the marker sits under it. The open source's pages sit under the track.

  Both fold to the rail: the same Track keys, small and in one column, the open source on the
  plate (owner, 2026-12-10; it was a lamp over the name). Pointing at a source opens a flyout of
  its pages, with the hover-intent timings (140 ms in, 260 ms out). A click opens the flyout too,
  and from the keyboard the flyout takes the focus. While hover panels are on, the rail peeks
  open instead.

- **SB-D2: shared pages on top, each source's pages under it.**
  - **Top of the sidebar:** Home, Explore, History and Settings, shared by every source.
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

- **SB-D7: Arrange sidebar.** There is one arrange mode for the sources block.
  - **Ways in:** the pencil at the end of the rule above the sources (shown on hover or focus),
    or right-clicking a source's name.
  - **Sources:** drag a source, or press Alt+Up/Down, to move it. This writes `[sources]` order
    through `set_source_order`, as Settings → Sources' arrows do. The move shows at once and
    goes back if the backend refuses it.
  - **Hiding:** the eye hides a source from the sidebar. Hiding does not turn the source off.
  - **Pages:** opening a source in the mode arranges its pages with the line, as My Collection's
    edit mode did. Pages under the line go under *Show more*.
  - **View:** the mode holds the choice "Show sources: Stacked | Switcher".
  - **Reset:** puts every source's pages back and shows every source. It keeps the order, the
    view, the open source and each Show more state.
  - **Ending it:** Done or Esc. The rest of the sidebar rests (dimmed, inert) while arranging.
    The rail has no arrange mode.

- **SB-D8: storage.** The view, the hidden sources, the open source and each source's pages live
  in localStorage `oxitide.sidebar-layout` (owner, 2026-12-09), beside where the collection
  layout lived.
  - **Migration:** on the first load the old `oxitide.collection-layout` becomes TIDAL's pages.
    Feed goes first, above the line, and the collection keeps its order, line and Show more state.
    The old key is left in place.
  - **Order:** the sources' order stays in config.

- **SB-D9: playlists.** *OxiTide playlists* (cross-source) sit fixed above the sources block.
  TIDAL's playlist tree sits inside TIDAL's section, after its pages (V2-D11). In the rail they
  are the one OxiTide playlists menu button, and TIDAL's tree is not shown.

- **SB-D10: the Rack keeps its shell.** Its library tray follows the order of TIDAL's pages.
  Feed is skipped, since it has its own selector key. The Rack looks the same as before.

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
- **The push:** a name moves up 9px (8px in the rail) over 260 ms ease-in-out when its key gets a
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
- **Arrange mode:** announces each move in a live region. The view choice is a radio pair.
- **Forced colours:** the record and the ring draw in `Highlight`, the dots in `CanvasText`, the
  plate is framed in `Highlight` and the track in `GrayText`.

## Open

- **Jellyfin (2.x):** it gets its page catalog in `lib/sidebarPages.ts` when it lands. With a
  fourth source the Track keys' names get about 54px each, so the track wraps (SB-D3).
