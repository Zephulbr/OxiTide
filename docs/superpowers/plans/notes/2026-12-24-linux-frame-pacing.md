# Linux: choppy animations on a fast monitor (2026-12-24)

**Status:** fixed on `v2/linux-smoothness` (from `release/2.x` at `5b92e104`), measured on the machine below. Not
checked: Wayland, a second monitor, NVIDIA. 1.x has the same problem; the fix ships with 2.0 only (owner, 2026-12-24).

- **Machine:** Linux Mint 27, Cinnamon on X11, Radeon RX 5700 XT (Mesa 26.2.4), 2560 x 1440 at 164.83 Hz, zoom 110 %,
  WebKitGTK 2.52.6.
- **Report (owner):** OxiTide on Linux feels slower and choppier than on Windows 11.

## Cause

WebKitGTK drew every page at 60 frames a second from a free-running timer, on a monitor that shows 165. The frames
were not in step with the screen, and there were a third as many as WebView2 draws. `webkit://gpu` said so (*VBlank
type: Timer, 60Hz*), and so did the journal: `no drm node with CRTC found`, `falling back to timer`.

- **The monitor was not found.** WebKit (`DisplayVBlankMonitorDRM.cpp`) takes the kernel connector whose size equals
  GDK's to the millimetre. X11 gives the size of the EDID's detailed timing, 597 x 336 mm, and the kernel its whole
  centimetres, 600 x 340 mm. WebKit's `main` still compares sizes for GTK 3, so an update does not fix it.
- **Behind that, a preference for about 60 fps** (`PreferPageRenderingUpdatesNear60FPS`): with the monitor found the page
  ran at 82, and at 165 only with the preference off.

The earlier Linux work (`2026-10-28-linux-home-lag.md`) was on a 60 Hz laptop, where neither shows.

## Fix

- **`crates/oxitide-app/src/linux_display.rs`.** The executable answers `gdk_monitor_get_width_mm` and `_height_mm`
  itself, with the kernel's size for that monitor (nearest size within 10 mm, then the mode). The preference is
  turned off through WebKit's feature list, looked up at run time (2.42 and later). When either fails, the page keeps
  the 60 Hz timer.
- **`ui/src/lib/frameGate.ts`.** The loops that run as long as playback does (the disc, the now-playing mark, Rack's
  levels) stay at 30 fps on a 60 Hz monitor and draw near 60 on one of 100 Hz and more: 55 at 165 Hz, 60 at 120 and
  240, 48 at 144, always a whole number of refreshes apart.

## Measured

Debug app with the production page, a synthetic library of 1,210 tracks, Atmosphere, window maximised. "Before" is the
same build with `WEBKIT_FORCE_VBLANK_TIMER=1`, the timer WebKit fell back to. Frames per second, and the 95th
percentile frame time:

| | Before | After |
|---|---|---|
| Albums, scrolling | 62, 17 ms | 156 to 165, 7 to 8 ms |
| Six page changes in a row | 59, 22 ms | 143, 9 ms |
| Sidebar folding | 62, 17 ms | 165, 7 ms |
| Queue opening and closing | 63, 17 ms | 163 to 164, 7 ms |
| Next track (the colour glide) | 62, 17 ms | 165, 7 ms |
| Now Playing opening | 63, 17 ms | 156 to 164, 7 to 9 ms |
| Now Playing closing | 62, 17 ms | 134 to 154, 8 to 13 ms |

- **Cost.** On X11 with GTK 3 WebKit copies the whole window through the CPU for each frame, about 2.1 ms at this size,
  whatever changed. A test page that moves a square held the app's main thread at 10 % of a core before and 26 % after.
  Paused and visible, the app uses 0.4 % and the page 0 %.
- **The loops:** Now Playing open and playing, 12 % of a core at 30 fps and 17 % at 55 (app and page, the frame counter
  included).
- **Packages:** the release binary keeps both symbols through LTO, and the deb and the AppImage (which brings its own
  WebKitGTK) both find the monitor.

**Measuring:** Cinnamon slows a covered window to one frame in six refreshes (36 ms), so a run counts only while the
window is on top. The first runs were wrong for that reason.

## Seen on the way

- **Albums takes 80 to 100 ms to open** with 110 albums, before and after: the page's script builds every card at once.
  `content-visibility`, no card transitions and no entrance animation made no real difference.
- **WebKit's web process often crashes while it exits** (`free(): corrupted unsorted chunks`, in EGL and Mesa teardown):
  2 of 5 quits on `release/2.x` as it was, 3 of 5 with the fix. The app has quit by then and nothing is lost, but the
  system may report a crash.
- **12-hour times on Cinnamon,** with its clock at 24 hours and the locale (`en_US`) at 12: fixed, Cinnamon's switch is
  asked in a Cinnamon session (`system_clock.rs`).
