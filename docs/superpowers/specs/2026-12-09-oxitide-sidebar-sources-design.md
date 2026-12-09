# The sidebar's sources block (design)

- **Date:** 2026-12-09
- **Status:** agreed with the owner, 2026-12-09, from the side-chat mock
  `sources-stacked-vs-switcher.html` (Stacked and Switcher, one model). Built on `v2/ui-polish`;
  plan `docs/superpowers/plans/2026-12-09-sidebar-sources.md`.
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
  exactly one open. It shows in one of two ways:
  - **Stacked (the default):** each source is a row with its name in small caps. The open source
    shows its pages, then its own playlists, under its name. A closed source is one row.
  - **Switcher:** the sources are keys in one row, and the open source's key is pressed in. Its
    pages sit under the row.

  Both fold to the same rail column. Each source shows as its lamp with its name under it, the
  open one pressed in. Pointing at a source opens a flyout of its pages, with the hover-intent
  timings (140 ms in, 260 ms out). A click opens the flyout too, and from the keyboard the flyout
  takes the focus. While hover panels are on, the rail peeks open instead.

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

- **SB-D5: dragging a track opens a source.** A drag that rests on a closed source's name or key
  for 600 ms opens it (the playlist folders' spring), so its playlists become drop targets.
  This goes through `lib/dragDrop.svelte.ts`.

- **SB-D6: the lamp.** Each source has a marker. It is a flat dot with no glow (Atmosphere AR-1).
  Its states:
  - **lit:** the app is playing from that source, in the source's own colour (`--source-*`, the
    search scope's colours);
  - **filling:** the source is working (a scan, indexing, analysis), its fill following the
    progress;
  - **`--warning`:** the source needs the user (signed out, offline, a drive away, needs setup);
  - **`--danger`:** the source failed;
  - **unlit:** at rest.

  Only one state shows, by that precedence: failure, then needs-the-user, then work, then playing.
  - **Words:** the open source's state is also shown in words ("Scanning 42%", "Offline"). In
    Stacked that is at the row's end; in the Switcher, on a line under the keys. Each
    source's accessible name carries the same words.
  - **Replaces the chip:** the lamp takes over from the sidebar's state chip. Settings → Sources
    keeps the chip.
  - **One component:** the look lives in `SourceLamp.svelte` alone, so it can change in one place.
    The owner is not yet sure of it, and its styling and motion are still being discussed.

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

DESIGN.md §2.3 allows transform and opacity only, so nothing animates its height.
- **In Atmosphere:**
  - source names glide to a new order (`animate:flip`, 180 ms);
  - an opened source's pages fade and rise in (180 ms, a local transition, so pages already
    open at mount do not play it);
  - the arrange rows slide with the drag, as the edit mode's did.
- **Studio** keeps the sidebar still.
- **Reduced motion** turns both off (`appearance.navMotion`).

## Accessibility

- **Stacked:** each source name is a disclosure button (`aria-expanded`, `aria-controls` on the
  open one).
- **Switcher:** a tab list (`role="tablist"`). The arrow keys, Home and End move between the
  keys, and the open key controls the tab panel.
- **Rail:** each source is a button with `aria-haspopup="menu"`. Its flyout is a menu: the arrows
  move, Esc closes and returns the focus, and Tab leaves it.
- **Names:** a source's accessible name is its name, plus its state while it has one
  (`nav.sourceWithStatus`). The lamp itself is hidden from assistive tech.
- **Arrange mode:** announces each move in a live region. The view choice is a radio pair.
- **Forced colours:** the lamp is a fill, so it takes system colours there.

## Open

- **The lamp's look and motion:** still in discussion (SB-D6).
- **Jellyfin (2.x):** it gets its page catalog in `lib/sidebarPages.ts` when it lands.
