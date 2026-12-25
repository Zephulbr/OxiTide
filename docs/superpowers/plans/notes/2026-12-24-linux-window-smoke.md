# Linux: OxiTide's title bar, checks

**Status:** open. The scripted half ran on 2026-12-24; the checks by hand have not started.

- Spec: `../../specs/2026-12-24-oxitide-linux-desktop-design.md`, track B. Plan: `../2026-12-24-v2.1-linux-window.md`.
- Machine: Mint 27, Cinnamon 6.8.7, GTK 3.24.52, WebKitGTK 2.52.6. The debug preview build with its own data folders.

## Scripted, in a nested X server with Muffin

Real pointer events; positions and sizes read from the X server, without the shadow.

| Check | Result |
|---|---|
| Drag by the bar | moved with the pointer, size kept |
| Resize from the right edge and the bottom-left corner | both followed |
| Double click, then the restore button | maximized without a shadow, back to the same size and place |
| Minimize button, then activated again | the same size and place |
| Six starts in a row | the same size and place each time |
| Tray, twice; mini player and back; mini player through the tray | sizes kept |
| Buttons on the left (`close,minimize,maximize:`) | drawn there, the sidebar steps down |
| `title_bar = "system"`, chosen in Settings | the system's frame from the next start |
| `XDG_CURRENT_DESKTOP=niri` | no bar, no shadow, no band |
| Right click on the bar | the window manager's menu under Metacity. Under a bare Muffin nothing, because Cinnamon draws that menu |
| Nested Wayland session (Muffin) | starts; the shadow is outside the window's geometry; none with niri's name |

After the tray the window comes back 23 to 25 px further left. The system's title bar does the same, so it is not new.

## Cost, on the real screen

Scrolling Settings at 1600 x 1000, window on top, 165 frames a second in every run. Percent of one core over 3.5 s.

| Title bar | App process | Web processes | Cinnamon |
|---|---|---|---|
| System | 16.0, 16.6, 16.0, 17.4 | 43 to 46 | 9 to 11 |
| OxiTide | 24.6, 24.3, 24.0, 22.6 | 43 to 56 | 10 to 11 |
| OxiTide, corners not cut (test build) | 21.4, 22.0 | 45 to 46 | 9 to 10 |

## By hand

| Check | Mint + Cinnamon | CachyOS + KDE | CachyOS + niri |
|---|---|---|---|
| The corners and the shadow look right, dark and light theme | | | |
| Drag to a screen edge: the desktop tiles the window; the corners are square then | | | – |
| Right click on the bar opens the desktop's menu | | | – |
| Change the button layout or the theme while OxiTide runs | | | – |
| Hi-Fi Rack, the mini player, sign-in, onboarding, Now Playing: nothing under the buttons | | | |
| The update badge beside the buttons | | | |
| A fractional scale: size kept over restarts, corners sharp | | | |
| No title bar, no gap at the top | – | – | |
| Is OxiTide's bar the right default here? (spec §10) | – | | – |
