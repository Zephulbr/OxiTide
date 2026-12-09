# Sidebar sources block: owner smoke

**Status:** open. Built on `v2/ui-polish` and checked in the dev app (Atmosphere):
- Stacked, with the old My Collection layout migrated into TIDAL's pages (Feed first);
- Arrange sidebar;
- the Switcher;
- the rail flyout.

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
- [ ] **Lamps:**
  - TIDAL's lamp lights in its colour while a TIDAL track plays, and Local's while a local
    one plays;
  - a rescan fills Local's lamp, with "Scanning n%" at the row's end;
  - unplugging a library drive shows the warning tone and "Drive not connected".
- [ ] **Drag a track:** dragging one onto a closed source's name and holding it there opens the
  source, and the track drops onto one of its playlists.
- [ ] **Arrange sidebar** (the pencil at the end of the rule, or right-click a source's name):
  - drag Local above TIDAL; Settings → Sources shows the same order after Done;
  - Alt+Up/Down moves a source and a page;
  - the eye hides Local from the sidebar but leaves it on;
  - the line moves pages under Show more;
  - Reset brings back every page and source;
  - Esc ends the mode.
- [ ] **Switcher:**
  - keys in one row, the open one pressed in;
  - the arrow keys move between them;
  - a scanning source's words show under the row.
- [ ] **Rail (Ctrl+B):**
  - each source's lamp and name;
  - pointing at one opens its flyout (with hover panels off);
  - Enter on a key opens the flyout with the focus in it, and Esc returns it.
- [ ] **Studio:** nothing in the block moves (names jump and pages appear in place).
- [ ] **Hi-Fi Rack:** the library tray follows TIDAL's page order.
- [ ] **The lamp's look:** keep it, change it, or swap it for another marker (the look is still being
  discussed).
