# Welcome to OxiTide 2.0: owner smoke

**Status:** open.

- Spec: `docs/superpowers/specs/2026-12-22-oxitide-welcome-2-design.md`; design: `ui/design/DESIGN.md` §2.21.
- Open it with Settings → System → Updates → **What's new in 2.0** (2.x builds), or in a dev build
  (`npm --prefix ui run app:dev`) with Settings → Developer → **Major update**, then Update now and Restart now.

## A. The screen

- [ ] It is a panel over the dimmed app, a good size for your window. A click beside it closes it; dragging the window
      by its top edge does not.
- [ ] The sleeves are dealt out; sweeping across them brings each forward, and the room's colour follows only where
      the pointer rests. No record shows. The large text under them says what the one in front is.
- [ ] A click on a sleeve opens its page: the stack shrinks into the corner and that sleeve's record comes out.
- [ ] The steps play one after another, at a pace you can read; a click or a key stops them. Each lights its line, acts
      itself out, and its arrow stays on the right part.
- [ ] Pointing at a small sleeve lifts it and says "Go to …"; a click goes there. "Up next" reads as a button.
- [ ] Arrange your sidebar: the pencil, dragging a row, an eye, Stacked and Switcher work, each lights its own step, and
      the real sidebar is as it was afterwards.
- [ ] TIDAL Connect: Show Connect devices, a speaker, then Stop. Stop lights the first step again, its arrow on the
      quality badge, as closing the menu does.
- [ ] Arrow keys, Enter and Escape; Escape on a page goes back, on the start it closes. Music and volume do not react.
- [ ] The mouse's Back button and Alt+Left lead to All features, and the page behind has not changed after closing.
- [ ] The small grey texts are easy to read on every page.
- [ ] Release notes open over it, and closing them leaves it open.

## B. "Try it", each from its own page

- [ ] Add a folder: Settings, at the music folders.
- [ ] Arrange my sidebar: the real sidebar starts arranging, also when it was collapsed.
- [ ] Open the output menu: the real menu opens. With no track loaded: Settings, at the output devices.
- [ ] Make a playlist: the dialog for a new playlist.
- [ ] After closing, a message says "Find this again in Settings → System → Updates." (after Make a playlist, once that
      dialog is closed). Opened from Settings, it closes without it.

## C. Around it

- [ ] The smallest window, a maximized one, and a zoomed one (Ctrl + plus).
- [ ] In Studio, in the light theme and in Hi-Fi Rack it looks the same; Rack shows no button on Arrange your sidebar
      and TIDAL Connect, but a line that says where to find that part. Casting works from there (Settings → Playback →
      Output).
- [ ] Your language: the texts fit and read well.
- [ ] The update itself: a 1.x install updated to 2.0 shows it once, after the login or setup, and not again.
