# Linux: a native feel, the desktop's colours, glass (design)

- **Date:** 2026-12-24
- **Status:** Approved (owner's go, 2026-12-24). Track A is built and merged; B, C and D1 are built for
  2.1 (all 2026-12-24). D2 waits for the KDE and niri machines.
- **Owner:** V
- **Scope:** the desktop app on Linux, on `release/2.x`. 1.x, Windows' behaviour and the phone remote do not
  change.
- **Settled by the owner (2026-12-24):**
  - Native means it *feels* native. It does not have to look like a GTK or Qt app.
  - The desktop basics (track A) may go into 2.0; the rest is 2.1. **Nothing here gates 2.0** (LX-D1).
  - Cinnamon gets glass from its wallpaper (LX-D18). The window controls wait for 2.1.
  - The System accent is off by default: the cover's accent is OxiTide's look.
  - Tests run on the Mint + Cinnamon install first. A CachyOS + KDE and a CachyOS + niri machine follow.
- **Builds on:** `2026-12-17-oxitide-translucent-atmosphere-design.md` (Glass; this is its Linux half, TA-D10, and
  Linux's part of the accent sources, TA-D4), its plan `plans/2026-12-23-v2.1-glass.md` (P-n), and
  `plans/notes/2026-11-27-linux-native-v2-checks.md`.
- **Not here:** frame pacing and animation smoothness, which have their own branch (`v2/linux-smoothness`).

## 1. Problem

OxiTide runs on Linux, but as a guest:

- Global hotkeys work through X11 only. In a Wayland session they do not fire, and nothing says so.
- File dialogs are GTK's, on KDE too.
- The window always has the system's title bar, while Windows has our own.
- It follows light and dark, but not the desktop's accent or colours. The people who theme their desktop most
  (Hyprland, niri) have no way to theme OxiTide.
- Glass is hidden on Linux.

## 2. What was measured

On 2026-12-24, on the owner's PC: Linux Mint 27, Cinnamon 6.8.7 on X11 (Muffin 6.8.9), GTK 3.24.52, WebKitGTK
2.52.6, Radeon RX 5700 XT, 2560 x 1440 at 165 Hz. Small test programs, not the app, unless it says so.

| # | Finding |
|---|---|
| F1 | **WebKitGTK drops a `backdrop-filter` that contains `url()`.** The whole filter goes, blur included, and the text behind stays sharp, while `CSS.supports` and the computed style both report it as working. Feature detection cannot find this. |
| F2 | **On a see-through page, blur alone leaks the sharp content**, as in Chromium (spike finding 9). The largest step between neighbouring pixels behind the glass was 158 of 255. With a 95 % base under the blur it was 8, and on an opaque page 4. |
| F3 | **CSS `AccentColor` is a fixed blue** (`#007aff`) in WebKitGTK, whatever the desktop's accent is. |
| F4 | **GTK's named colours give the desktop's palette**, and its selection colour equals the portal's `accent-color` (`#1f9ede`). |
| F5 | **A running GTK 3 app does not see a changed `~/.config/gtk-3.0`.** Replacing the imported `colors.css` changed nothing, and neither did switching the theme name away and back, which is the hook the matugen templates use. Loading `gtk.css` into a provider of our own gave the new colour, and a file monitor reported the replacement. |
| F6 | **Only an empty GTK title bar keeps the shadow.** A window with an empty title bar gets GTK's shadow (26, 26, 23, 29 px), none when maximized. With decorations off it gets none, with or without that title bar. Set after the window is realized, it works but GTK logs a warning. |
| F7 | **The widget's size then includes the shadow** (352 x 172 for a 300 x 120 window); `gtk_window_get_size` does not. tao 0.37.1 keeps the configure event's size (source), so a saved size could grow at every start. |
| F8 | **Muffin has no blur protocol** (no such name in its library), and Cinnamon's portal has no `GlobalShortcuts`. |
| F9 | **The portal takes only an app ID that has an installed desktop file.** `OxiTide` was accepted (the deb's `OxiTide.desktop`), `oxitide` and the reverse-DNS identifier were refused. |
| F10 | **A blurred wallpaper is cheap to make:** 3984 x 2241 loaded at 480 px wide in 63 ms, blurred in 6 ms, 4 KB as JPEG. |
| F11 | **GTK 3 costs the app process about twice GTK 4** per frame: 4 % against 1.7 % of a core at 30 painted frames a second, the same page at 1700 x 1000, same WebKitGTK version. A rough run of 4 s each. |
| F12 | **On X11 the wallpaper can be read as the desktop shows it.** The root window's `_XROOTPMAP_ID` names a pixmap with every monitor's background, already scaled and placed. On Cinnamon it equals the screen pixel for pixel; 2560 x 1440 is read and shrunk in 29 ms. |

From sources, not tested here:

- **`ext-background-effect-v1`**, the shared Wayland blur protocol, is in KWin 6.7, Mutter 51, niri 26.04, COSMIC
  1.11 and Hyprland (0.56 in its release notes). Sway, labwc, river, Wayfire and Muffin lack it
  ([support table](https://wayland.app/protocols/ext-background-effect-v1)). KWin before 6.7 has the older
  `org_kde_kwin_blur`, which 6.7 removed ([Zen](https://github.com/zen-browser/desktop/discussions/13075)).
- **Hyprland 0.56 and later:** a window that binds the protocol and sets no region gets no blur, even where the
  user's own rules would have blurred it ([report](https://github.com/omacom/omarchy/issues/15793)).
- **A GTK 3 / WebKitGTK app already does this** through `gdkwayland-sys`, which is in our `Cargo.lock`
  ([Chatpane](https://github.com/kristofferR/Chatpane/pull/544)). Its pitfalls are in LX-D19.
- **Global shortcuts portal:** GNOME 48+, KDE and Hyprland have it; wlroots compositors do not. niri 26.04 offers
  the interface but binding fails or hangs
  ([ArchWiki](https://wiki.archlinux.org/title/XDG_Desktop_Portal),
  [report](https://github.com/anomalyco/hex/issues/1014)).
- **Accent in the portal:** GNOME 47+, KDE and Cinnamon (xapp) report one; the plain GTK backend and Hyprland's do not
  ([overview](https://github.com/irori-app/irori/pull/53)).
- **Tauri's AppImage** forces `GDK_BACKEND=x11` and a fixed `GTK_THEME`
  ([script](https://github.com/tauri-apps/linuxdeploy-plugin-gtk/blob/master/linuxdeploy-plugin-gtk.sh)).

## 3. Decisions

### Release and structure

| # | Decision |
|---|---|
| LX-D1 | **Nothing here gates 2.0** (owner). Each item is its own PR. What is merged into `release/2.x` when `v2.0.0` is tagged ships in it; the rest moves to 2.1 without a decision or a note in the release gate. Only track A may merge before the tag, and only while it delays nothing: that gate takes fixes only by now, and this is the owner's exception to it. Tracks B to D merge after the tag, like Glass (P-1). |
| LX-D2 | **Ask what the desktop can do, not what it is called.** Blur, shortcuts, accent and dialogs are found by asking the compositor, the portal or GTK. Names (`XDG_CURRENT_DESKTOP`) are used only where there is nothing to ask: tiling compositors (LX-D11), the wallpaper's setting (LX-D18) and KDE's colours (LX-D13). |
| LX-D3 | **One folder for it:** `crates/oxitide-app/src/linux/`. GTK, GDK and Wayland types do not leave it; the rest of the app sees plain Rust types. Tauri plans GTK 4 for version 3, with no date, and this keeps that move small. We do not ship a fork of Tauri for it. |

### Track A: the basics (2.0 if ready, else 2.1)

| # | Decision |
|---|---|
| LX-D4 | **File dialogs through the portal.** `tauri-plugin-dialog` gets `default-features = false, features = ["xdg-portal"]`. KDE then shows its own dialog. Cinnamon goes on showing GTK's. If the portal fails, the plugin's library falls back to `zenity`. This covers the music folder, the cache folder, playlist import and export, and the cover picker. The profile picture's `<input type="file">` is WebKit's own and stays. Menus and drop-downs are ours and stay. |
| LX-D5 | **Commands for any desktop's own shortcuts,** on Linux: `--toggle-window`, `--play-pause`, `--next`, `--previous`, `--volume-up`, `--volume-down`. They run the same `HotkeyAction`s as the hotkeys. A command is handled before anything else in `main`: it calls the running app over D-Bus, the way the single-instance plugin does for a second launch, and ends. So it pays for no startup and writes nothing (37 ms, against 2.1 s for a second launch, both debug builds). Only a single argument that matches exactly counts, so a `tidal://` link is never read as one. Without a running app, `--toggle-window` starts it and the others exit with status 1 and one line on stderr. A plain second launch shows the window, as now. Windows ignores them: its global hotkeys work everywhere. |
| LX-D6 | **Global hotkeys pick a way that works.** The session decides, not GDK's backend, because the AppImage runs on X11 inside a Wayland session. **X11 session:** as today. **Wayland session:** the `GlobalShortcuts` portal, with all six actions and our keys as the preferred ones; the desktop's dialog has the last word. **Neither:** none. The portal counts as working only when `BindShortcuts` has answered. The user may be reading the desktop's dialog, so the answer has no limit: until it comes, Settings says it is waiting for the desktop and already shows the commands. Every call itself has a limit of 5 s, which also catches a portal that hangs (niri 26.04). A failure lasts until the next start. Binding is asked for only when the user presses *Set up…*, at a start after they did, or once if they have hotkeys from an X11 session. A closed dialog is a no, and it is kept (`[hotkeys] portal = false`). |
| LX-D7 | **Settings says which one it is.** With the portal, the rows show the keys the desktop reports. *Set up…* asks for them, and *Change…* opens the desktop's own dialog where the portal has one (version 2). With none, each row shows its command from LX-D5 with a copy button, under one line that says why. The text "another app may be using it" is never shown for a session that cannot do hotkeys. |
| LX-D8 | **One app ID, the installed desktop file's name.** `media_controls::desktop_entry` already finds it (`OxiTide` for the deb, `oxitide` for the AUR). In a Wayland session the program name is set to it before GTK starts, so the window's `app_id` matches the desktop file and bars and docks find the icon. The hotkeys register the same ID with the portal (`org.freedesktop.host.portal.Registry`) as the first call on a connection of their own, because the file dialogs already use another one. X11 keeps `oxitide-app`, which `StartupWMClass` names. With no desktop file installed, nothing is registered and nothing fails. |
| LX-D9 | **The AppImage stays as it is:** X11, GTK's default theme, updates itself. It gets the dialogs, the shortcuts, the accent and the colour file, but no compositor blur. The Linux notes say to take the deb or the AUR package for a Wayland desktop. |

### Track B: the window

| # | Decision |
|---|---|
| LX-D10 | **Our title bar on Linux,** with the parts Windows uses (`WindowControls.svelte`, `lib/titlebar.ts`, `--titlebar-h`). `[ui] title_bar = "auto" \| "oxitide" \| "system"`, in Settings → Window layout as **Title bar**, on Linux only. A change takes effect at the next start. |
| LX-D11 | **Auto** is OxiTide's bar on ordinary desktops and none at all on tiling compositors: no buttons, no drag band, `--titlebar-h: 0`. The list is short and in one place: Hyprland, niri, sway, river, i3, bspwm, mango. Someone who floats their windows there picks *OxiTide*. |
| LX-D12 | **The desktop decides how the bar behaves,** live, from GTK's settings. *Buttons:* `gtk-decoration-layout` gives their order, their side and which exist (GNOME's default is close only). *Clicks:* double and right click do what `gtk-titlebar-double-click` and `-right-click` say; right click opens the desktop's window menu. *Dragging* is handed to the window manager, so Cinnamon's edge tiling keeps working. There is no Snap Layouts flyout. The buttons keep our drawing. |

How the window is made (F6, F7):

- An empty GTK title bar, set in `titlebar::install` before the first show, with decorations left **on**. GTK then
  draws the shadow and gives the resize edges. Turning decorations off, as on Windows, loses the shadow.
- On a tiling compositor decorations are off when the window is **created** (`context.config_mut()` before the
  builder runs). A later switch is too late on Wayland
  ([report](https://github.com/unslothai/unsloth/pull/15568)).
- `stored_extent` and `note_resized` read `gtk_window_get_size` on Linux, never the widget's or tao's size.
- Corners: the page is square over GTK's rounded frame. Track B starts with a small test of rounding the page itself
  (`border-radius` on the root over a see-through window). If that costs frames, the corners stay square.
- The update badge sits beside the buttons on whichever side they are; with no bar it is the sidebar's card, as with
  the system frame today.

### Track C: the desktop's colours

| # | Decision |
|---|---|
| LX-D13 | **Three sources, first match wins:** (1) the user's colour file (LX-D15); (2) on Plasma, KDE's `kdeglobals`, read as text, so Qt is never loaded; (3) GTK's named colours. For the accent alone, the portal comes between (1) and (2). The room (background, surfaces, text, lines) comes from one source as a whole, the first that has a background, because half of one theme on half of another cannot be read; the accent and the signal colours come each on their own. A setting overrides the choice: **Auto**, **GTK**, **KDE / Qt**, **File**, of which only those with colours are shown. Where `GTK_THEME` is set (the AppImage), GTK's colours are skipped, since they are not the user's. |
| LX-D14 | **Two uses, both optional.** *System accent:* the accent row's **System** (TA-D4, P-9), hidden on Linux until now; it is offered when any source has an accent. *Desktop tone:* a fourth **Tone** in Studio, after Warm, Neutral and Black, which takes background, surfaces, text and lines from the desktop too. Atmosphere, Glass and Rack keep their rooms, because a cover or a lamp lights those. Both are off by default. |
| LX-D15 | **The colour file:** `colors.toml` in the app's config folder (`~/.config/oxitide/` in a release build). Section 4 has its keys. Every key is optional; one that is missing comes from the next source, one that is not a colour is ignored. A file that does not parse changes nothing: the last good colours stay, and Settings shows the line. It holds colours only, no CSS: our tokens change between versions, and a stylesheet could hide anything. The app never writes it. |
| LX-D16 | **It follows live.** The portal's `SettingChanged`, GTK's theme name, and file monitors on `colors.toml`, `gtk-3.0/` and `kdeglobals`, gathered over 150 ms because tools write several files. GTK's user files are read again through a CSS provider of our own (F5). Nothing is read or followed until something asks: a look that uses the colours, or their rows in Settings. |
| LX-D17 | **Readable whatever the source says.** Accents go through `seed_palette` (plan step 20), fitted to the tone's own surface. The Desktop tone keeps the source's background, unless it is so grey that no text could reach 7:1 on it, and fits the rest in OKLCH to its hardest surface: text at 7:1, muted text and signal colours at 4.5:1. The surface steps come from the background when the source has none. The tone's light or dark follows its background, not the theme setting, which is shown as set by the desktop while the tone is on. Tests run it over real palettes (Mint-Y, Breeze, Adwaita, Catppuccin, Gruvbox and others) and three that are unreadable as they are. |

Templates that write `colors.toml` go to the
[matugen collection](https://github.com/InioX/matugen-themes) and
[Noctalia's](https://github.com/noctalia-dev/community-templates), once the file has shipped and its keys are fixed.
`docs/linux-theming.md` has the keys and a template for matugen and pywal. Sending anything to those projects is the
owner's step.

### Track D: Glass

| # | Decision |
|---|---|
| LX-D18 | **Wallpaper glass** needs nothing from the compositor, so it works on Cinnamon, X11 and Sway. OxiTide draws a blurred copy of the wallpaper as its own background, as Mica does on Windows. Other windows do not show through. The window stays **opaque**, so the panels' blur works as in Atmosphere (F2) and there is no see-through window to pay for. It is made small and blurred **once** in Rust (F10); no CSS filter runs on it. First comes the picture the user chose; then, on X11, the screen's own background (F12), which works on any desktop or tool that sets one and lines up with it; then the file named in Cinnamon's, GNOME's or MATE's settings or Plasma's config. All are followed live. Where nothing is found, Glass shows the album art and says that a picture can be chosen. |
| LX-D19 | **Compositor blur** shows what is really behind, where the compositor offers it: `ext-background-effect-v1`, else `org_kde_kwin_blur`. Our objects are made on GTK's own Wayland connection, in a queue of our own, on the main thread. The rules that Chatpane's and Hyprland's reports give: bind only while Glass is on, and always set a region then; make the effect again at every map, since GTK destroys the surface when the window hides; never touch a destroyed surface, which ends GTK's connection; follow the capability event, and fall back when blur goes away. X11 has none, KWin's included. |
| LX-D20 | **Material,** in Settings while Glass is on: **Blur** and **Wallpaper**, as Acrylic and Mica are on Windows. Only what works is offered, and Blur is the default where it does. Until D2 there is only the wallpaper, so the row is *Wallpaper*: *Choose a picture…* and *Use the desktop's*. If neither works, Glass shows the album art and says why (P-7). niri blurs only the wallpaper unless the user's rule says otherwise; that is their setting, and we leave it. |
| LX-D21 | **The panels need Linux's own recipe under Blur** (F1): `backdrop-filter: blur()` over a 95 % base in the glass ground's colour, never `url()`. Under Wallpaper the page is opaque, so they keep Atmosphere's glass; only the player bar's veil is a shade of the glass, not Atmosphere's brown. A test on `glass.css` fails if a rule that reaches Linux has `url()` in a `backdrop-filter`. |
| LX-D22 | **Contrast.** Under Wallpaper we make what is behind: the picture's brightness is pressed into a fixed range (18 to 92 of 255 in dark, 172 to 246 in light), its colours strengthened first. The text then reads on a white wallpaper as on a black one, and the accents keep P-5's grounds: in dark the brightest spot is about 70 under the starting tint of 40, beside P-5's 67; in light nothing is as dark as its 148. Under Blur the compositor adds no tint of its own, so its slider starts at 55 % alpha (TA-D3) until it has been seen on KDE and niri. |
| LX-D23 | **The wallpaper stays private.** Its path and picture never go into a log, the diagnostics or the phone remote, and are never sent anywhere. The page gets it through the `oxiart` protocol under a fixed name, never a path. |

**Lining it up.** On X11 the app knows where its window is, so the picture can stand still while the window moves over
it, which looks far more like glass, and is what Mica does. **Settled by the owner (2026-12-24): it stands still.**
Every step of a drag then presents a frame, so moving the window costs clearly more than in Atmosphere. Scrolling costs
a little more, and at rest nothing (`plans/notes/2026-12-24-linux-glass-smoke.md`, "Cost"). There is no setting for it.
On Wayland, where an app cannot know its position, the picture covers the window and moves with it. Should a drag
stutter on a slower computer, fixing the picture to the window there is the way out.

## 4. The colour file

```toml
# ~/.config/oxitide/colors.toml. Every key is optional.
mode = "dark"            # "dark" or "light"; else worked out from the background
background = "#1a1b26"
surface = "#24283b"      # panels and cards
text = "#c0caf5"
text_muted = "#9aa5ce"
accent = "#7aa2f7"
line = "#414868"
error = "#f7768e"
success = "#9ece6a"
warning = "#e0af68"

# Optional: used instead of the keys above when the theme is light (or dark).
[light]
background = "#e1e2e7"
text = "#3760bf"
accent = "#2e7de9"
```

Colours are `#rgb` or `#rrggbb`. Files over 64 KB are refused. Unknown keys are ignored, so a later version can add
some.

| Token | From the file | GTK | KDE |
|---|---|---|---|
| `--bg` | `background` | `theme_bg_color` | `Colors:Window` / `BackgroundNormal` |
| `--surface-*` | `surface`, else steps from `background` | `theme_base_color` | `Colors:View` / `BackgroundNormal` |
| `--text` | `text` | `theme_fg_color` | `Colors:Window` / `ForegroundNormal` |
| `--text-muted` | `text_muted`, else `text` mixed into the background | the mix | `ForegroundInactive` |
| accent roles | `accent` | `accent_bg_color`, else `theme_selected_bg_color` | `AccentColor`, else `Colors:Selection` |
| `--line` | `line`, else from `text` | `borders` | from `text` |
| `--danger`, `--success`, `--warning` | the same names | `error_color`, `success_color`, `warning_color` | `ForegroundNegative`, `Positive`, `Neutral` |

## 5. Config, and going back to an older version

An older version resets every setting when it meets a value it does not know (P-2). So there are new keys only, never a
new value in an old key. The Desktop tone is `InstrumentTone::Desktop` in Rust and over IPC, and a pair in the file:

```toml
[ui]
title_bar = "auto"          # or "oxitide", "system"
instrument_tone = "neutral" # what an older version shows
desktop_tone = true

[linux]
color_source = "auto"       # or "gtk", "kde", "file"
wallpaper = ""              # a picture chosen by the user
glass_material = "auto"     # or "blur", "wallpaper" (D2)

[glass]
wallpaper_tint = 40         # beside acrylic_tint and mica_tint
blur_tint = 69              # 55 % alpha on the 0–80 % scale (D2)
```

The first frame mirrors the Desktop tone's background and text in localStorage, as tone and theme already are, and
`window::boot_background` uses the same value, so the window never flashes another colour.

New commands go in `generate_handler!` and are `NOT_EXPOSED` to the phone remote. All text goes through `t()` with
translator notes, and the new rows get settings-search entries.

## 6. Order of work

| Step | Release | Needs | Can be checked on Mint |
|---|---|---|---|
| A1 File dialogs (LX-D4) | 2.0 if ready | – | that nothing changed; the difference shows on KDE |
| A2 Commands (LX-D5) | 2.0 if ready | – | fully |
| A3 App ID (LX-D8) | 2.0 if ready | – | that X11 is unchanged; the Wayland session for the rest |
| A4 Hotkeys on Wayland (LX-D6, D7) | 2.0 if ready | A1 (the portal crate), A2, A3 | the "not available" case, in Cinnamon's Wayland session |
| B Window controls (LX-D10 to D12) | 2.1 | – | fully, on X11 |
| C1 Sources, System accent (LX-D13, D14, D16); built 2026-12-24 | 2.1 | the Glass plan's phase 4 | GTK, portal and file; KDE later |
| C2 Desktop tone, colour file, `kdeglobals` (LX-D15, D17); built 2026-12-24 | 2.1 | C1 | fully |
| D1 Wallpaper glass (LX-D18, D22, D23); built 2026-12-24 | 2.1 | `v2.1/glass` | fully |
| D2 Compositor blur (LX-D19 to D21) | 2.1 | D1 | no: KDE and niri |

A1 to A3 do not depend on each other. B, C and D are independent tracks. Each track in 2.1 gets a plan before it is
built; track A is small enough to be built from this spec.

## 7. Checks

Each track has a smoke note in `plans/notes/`, with one column per machine. The unit tests that matter most: reading
`gtk-decoration-layout`, choosing the hotkey way, parsing arguments, the colour file, the sources' order, the contrast
fit, and the config read by 2.0's parser.

- **Mint + Cinnamon, X11:**
  - The window keeps its size over five restarts, and through the mini player, maximize and the tray.
  - Edge tiling, double click, the window menu, resizing from every edge, the shadow.
  - Changing the theme or accent in Mint's settings shows within a second.
  - Changing the wallpaper, moving the window, a second monitor.
- **Mint + Cinnamon, Wayland session:** starts, the dock icon, the hotkeys' line in Settings, the commands.
- **CachyOS + KDE:** KDE's file dialog, the portal's hotkeys over a restart, KWin's blur and turning it off live,
  colours from `kdeglobals`, a fractional scale.
- **CachyOS + niri:** no title bar, the dock icon, `BindShortcuts` failing or hanging without harm, blur with niri's
  default and with a rule, a matugen run.
- **AppImage,** in an X11 and a Wayland session.
- **Performance,** compared with Atmosphere on the same machine, from `/proc` (`docs/agents/perf.md`): idle, scrolling
  and playing, for each glass material and the title bar. Glass may not cost more than album art at idle or while
  playing. If it does, it is not the default material, and Settings does not hide the cost.

## 8. Risks

- **The empty title bar relies on GTK 3's behaviour** and on Tauri setting nothing over it. *System* in the setting is
  the way back.
- **A Wayland mistake ends the app,** since our objects share GTK's connection. That is why LX-D19 is last, on its own,
  and off unless Glass is on.
- **Portals differ.** Each is asked once, with a limit where no dialog is involved, off the main thread, and failure
  leaves what we have now.
- **Theme tools write files at any moment.** A half-written file is a parse error, which keeps the last good colours.
- **New dependencies:** `ashpd` and the `wayland-*` crates come with the portal dialogs (D2 uses the latter). The
  commands and the shortcuts use `zbus`, which was already there. `cargo audit` and `THIRD_PARTY_NOTICES.md` as usual.

## 9. Out of scope

GTK 4 before Tauri ships it, a Flatpak, user stylesheets, blur on X11 (the Blur Cinnamon extension included), reading Qt
style plugins (Kvantum), window rules written into the user's compositor config, and the Rack's lamp following the
desktop.

## 10. Open questions (owner)

1. **Title bar, Auto on KDE:** OxiTide's bar, as designed, or KDE's own? To be decided on that machine.
2. ~~Does the lined-up wallpaper feel right while the window is dragged?~~ Settled 2026-12-24: it stands still (track D,
   "Lining it up").
