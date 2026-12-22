# V2: the Artists panel, wider and opening into the page: smoke

**Status:** OPEN: owner smoke not run

Branch `v2/artists-panel`, on `release/2.x`. Mocked with the owner's library 2026-12-22, agreed
the same day. Design: `ui/design/DESIGN.md` §2.1 (the Artists pages); code: `docs/agents/ui.md`.

What changed: *Show all artists* is gone (the Local page lists everyone); the panel runs to the
page's right edge with its tracks beside its albums; up to eight albums, oldest first; an artist
with fewer than three played tracks lists its tracks; Play and Shuffle match the artist page; the
panel grows into the artist page's header when it opens. The library has a `year` track order.

## Checklist

- [ ] Local, a wide window: the panel ends level with the sort key; Daft Punk (one album) and
      The Rolling Stones (24) both look balanced.
- [ ] Local: a guest (Dawid Podsiadło) is listed, shows "1 track", and plays.
- [ ] Open, and a click on a row, grow the panel into the page with no blink; also with the list
      scrolled well down, and in the light theme, Studio and Hi-Fi Rack.
- [ ] TIDAL's Artists: the same, for an artist not opened before (its page loads first).
- [ ] The queue docked and a small window: the panel stacks, then gives way to the list.
- [ ] Play, Shuffle and a click on a track play in the panel's order.
- [ ] Windows' animations off: the page simply appears.
