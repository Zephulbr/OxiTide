# Linux: the system accent and the desktop's colours, checks

**Status:** open. The scripted half ran on 2026-12-24; the checks by hand have not started.

- Spec: `../../specs/2026-12-24-oxitide-linux-desktop-design.md`, track C.
- Machine: Mint 27, GTK 3.24.52, WebKitGTK 2.52.6. The debug preview build with its own data folders, in a nested X
  server.

## Scripted

| Check | Result |
|---|---|
| Accent from a stand-in portal, both versions of its interface | read, and a change followed |
| A portal with no accent set, and one without the setting | GTK's accent |
| GTK colours rewritten the way matugen does it, with a line GTK 3 cannot read beside them | followed |
| Desktop tone, Mint-Y-Dark-Aqua and Mint-Y | the themes' own backgrounds and surfaces, dark and light |
| `colors.toml` appears, changes from Catppuccin Mocha to Solarized Light, and breaks | followed; broken, the last good colours stay and the line is named |
| *Colors from* on GTK with a colour file there | GTK's colours |
| Restart | the same tone, `instrument_tone = "neutral"` and `desktop_tone = true` in the config |

15 palettes, three of them unreadable as they are, are fitted in `desktop_tone.rs`'s tests: text at 7:1 and muted text at
4.5:1 on every surface.

## By hand

| Check | Mint + Cinnamon | CachyOS + KDE | CachyOS + niri |
|---|---|---|---|
| System accent: change it in the desktop's settings | | | |
| Desktop tone: change the theme, light and dark | | | |
| Start with the Desktop tone: no flash of another colour | | | |
| Queue, menus, dialogs, Now Playing and the mini player in it | | | |
| *Colors from* offers KDE / Qt, and Auto takes it | – | | – |
| A matugen (or pywal) run with `docs/linux-theming.md`'s template | | | |
| Windows: the accent row's System, and changing the accent in Windows' settings (any Windows 11) | | | |
