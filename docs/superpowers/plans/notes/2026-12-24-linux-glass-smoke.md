# Linux: Glass from the wallpaper, checks

**Status:** open. The scripted half and the cost ran on 2026-12-24; of the checks by hand, one is settled.

- Spec: `../../specs/2026-12-24-oxitide-linux-desktop-design.md`, track D, step D1.
- Machine: Mint 27, Cinnamon 6.8.7 on X11, GTK 3.24.52, WebKitGTK 2.52.6. The preview build with its own data folders,
  in a nested X server with Muffin, its background set as Cinnamon sets it.

## Scripted

| Check | Result |
|---|---|
| The screen's background as read, against a picture of the real desktop | equal, pixel for pixel; read and shrunk in 29 ms at 2560 x 1440 |
| Glass lines up with the desktop behind the window, three places | the picture in the window correlates with that part of the wallpaper: 1.0, 0.98, 0.89 |
| The window dragged, the wallpaper changed | both followed |
| Light theme | the light range, readable |
| No wallpaper anywhere | album art, and the line under Wallpaper that says so |
| A picture from `[linux] wallpaper` | shown, covering the window |
| *Use the desktop's* after it | the desktop's wallpaper again, lined up; the key is empty in the config |
| Settings → System → the diagnostics | "wallpaper, from the screen"; no path, no name |

Whatever the wallpaper, from black to white, `linux/wallpaper.rs`'s tests hold the result to the range of brightness the text
needs.

## By hand

| Check | Mint + Cinnamon | CachyOS + KDE | CachyOS + niri |
|---|---|---|---|
| Drag the window: the picture stands still, without wobble or stutter | the owner keeps it still (2026-12-24, spec §10) | – | – |
| Drag, scroll, play: as smooth as Atmosphere | | | |
| Change the wallpaper in the desktop's settings; a slideshow | | | |
| *Choose a picture…*, then *Use the desktop's* | | | |
| Dark and light; the Tint slider and its three colours | | | |
| Start with Glass: no flash of another colour | | | |
| Mini player, Now Playing, queue, menus and dialogs over it | | | |
| Two monitors; another scale | | | |
| A Wayland session finds the wallpaper from the settings (Plasma, GNOME); niri asks for a picture | – | | |

## Cost

On the real screen (2560 x 1440 at 165 Hz, Cinnamon on X11), a debug build, 1600 x 1000 on top, two runs of each look in
turn. Per cent of one core, app process / web process:

| | Atmosphere | Glass |
|---|---|---|
| At rest, just after the start | 7–8 / 14–16 | 6 / 14 |
| Scrolling Settings, 165 frames/s in both | 16–17 / 42–43 | 16–18 / 48–50 |
| The window moved without a pause | 8 / 5 | 25–28 / 43–55 |

So only moving the window costs, because the page draws a frame for each step to keep the picture still. It got about 151
places a second, 12 ms or less apart in 95 % of them. The window was moved by a script, not dragged; nothing played, so
Atmosphere had no album art. On Wayland the picture covers the window and moving costs nothing more.
