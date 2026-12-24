# Welcome to OxiTide 2.0: owner smoke

**Status:** section E passed (owner, 2026-12-24). Section D (the Mixes page): the owner tried it on the dev build of `v2/welcome-mixes` on 2026-12-23 and said
it looks good; its items were not ticked one by one. A to C were ticked as a whole by the owner the same day, on the dev
build of `v2/welcome`. C's last item (a real 1.x install updating) needs a 2.0 installer, so it comes back with the 2.0
release smoke.

- Spec: `docs/superpowers/specs/2026-12-22-oxitide-welcome-2-design.md`; design: `ui/design/DESIGN.md` §2.21.
- Open it with Settings → System → Updates → **What's new in 2.0** (2.x builds), or in a dev build
  (`npm --prefix ui run app:dev`) with Settings → Developer → **Major update**, then Update now and Restart now.

## A. The screen

- [x] It is a panel over the dimmed app, a good size for your window. A click beside it closes it; dragging the window
      by its top edge does not.
- [x] The sleeves are dealt out; sweeping across them brings each forward, and the room's colour follows only where
      the pointer rests. No record shows. The large text under them says what the one in front is.
- [x] A click on a sleeve opens its page: the stack shrinks into the corner and that sleeve's record comes out.
- [x] The steps play one after another, at a pace you can read; a click or a key stops them. Each lights its line, acts
      itself out, and its arrow stays on the right part.
- [x] Pointing at a small sleeve lifts it and says "Go to …"; a click goes there. "Up next" reads as a button.
- [x] Arrange your sidebar: the pencil, dragging a row, an eye, Stacked and Switcher work, each lights its own step, and
      the real sidebar is as it was afterwards.
- [x] TIDAL Connect: Show Connect devices, a speaker, then Stop. Stop lights the first step again, its arrow on the
      quality badge, as closing the menu does.
- [x] Arrow keys, Enter and Escape; Escape on a page goes back, on the start it closes. Music and volume do not react.
- [x] The mouse's Back button and Alt+Left lead to All features, and the page behind has not changed after closing.
- [x] The small grey texts are easy to read on every page.
- [x] Release notes open over it, and closing them leaves it open.

## B. "Try it", each from its own page

- [x] Add a folder: Settings, at the music folders.
- [x] Arrange my sidebar: the real sidebar starts arranging, also when it was collapsed.
- [x] Open the output menu: the real menu opens. With no track loaded: Settings, at the output devices.
- [x] Make a playlist: the dialog for a new playlist.
- [x] After closing, a message says "Find this again in Settings → System → Updates." (after Make a playlist, once that
      dialog is closed). Opened from Settings, it closes without it.

## C. Around it

- [x] The smallest window, a maximized one, and a zoomed one (Ctrl + plus).
- [x] In Studio, in the light theme and in Hi-Fi Rack it looks the same; Rack shows no button on Arrange your sidebar
      and TIDAL Connect, but a line that says where to find that part. Casting works from there (Settings → Playback →
      Output).
- [x] Your language: the texts fit and read well.
- [x] The update itself: a 1.x install updated to 2.0 shows it once, after the login or setup, and not again.

## D. The Mixes page (2026-12-23)

- [ ] The tape is the fifth record on the start, and all of them still fit; the tour ends on Mixes with Get started.
- [ ] The steps play: Mixes opens under Local, the covers change, one mix is saved into the sidebar's playlists.
- [ ] By hand: the Mixes entry, each of the four mixes, Save as playlist.
- [ ] Open Mixes: the real Mixes page, in Rack too.
- [ ] The smallest window: words, covers and the button do not touch.
- [ ] Your language: the texts fit and read well.

## E. The TIDAL Connect page's start (2026-12-24, WL-D23)

- [x] The page opens with the menu closed and the arrow on the quality badge; a click there opens the menu and moves on
      to Show Connect devices. Left alone, the menu opens by itself with that second step. (Owner, 2026-12-24: passed as
      a whole, with the Settings buttons of the same PR, #115.)
