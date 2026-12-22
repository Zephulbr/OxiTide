# A translucent background for Atmosphere (design)

- **Date:** 2026-12-17
- **Status:** draft, from a design chat with the owner on 2026-12-17. It is a 2.1 candidate (on
  `release/2.x`, after 2.0). The Windows spike (TA-D9) gates the plan. The tint's floor and
  default and a few others are still open (Open questions).
- **Spike, 2026-12-20:** the Windows half has run (note
  `docs/superpowers/plans/notes/2026-12-20-translucent-window-spike.md`). Acrylic, Mica and Mica Alt
  draw and switch live once the boot background is transparent (TA-D7). An unclamped cover wash
  fails (TA-D5). The perf runs are in the note. The owner's hands-on checks are open.
- **Owner's choices in the test build, 2026-12-22:** frosted floating glass (TA-D7), one recipe with
  settings for every floating panel (TA-D11), no bar fade, and grain as a setting.
- **Builds on:** the Atmosphere record (`2026-09-25-oxitide-2b-visual-foundation-atmosphere-design.md`,
  its §5.3 contrast chain) and rules addendum (`2026-10-15-oxitide-atmosphere-rules-addendum.md`),
  `ui/design/atmosphere/DESIGN.md`, and the Rack lamp's colour choice (RK-D8/RK-D9) for the
  picker's shape.

## Problem

Atmosphere lights the room with the playing cover, blurred to fill the window. The owner wants a
variant in which the window itself is see-through. The desktop and the windows behind it show
through, blurred, with Atmosphere's glass, type and motion on top. The accent then comes from the
cover, from a colour the user picks, or from the system. This is a common look for Linux apps, so
Linux gets it too, not only Windows.

## The materials

Checked against the versions in `Cargo.lock` (tauri 2.12.0, window-vibrancy 0.8.1):

- **Acrylic** blurs whatever is behind the window, live: other windows and the desktop. On
  Windows 11 build 22523 and later, Tauri's `Effect::Acrylic` sets DWM's system backdrop
  `DWMSBT_TRANSIENTWINDOW`, which DWM draws. It is not the older
  `SetWindowCompositionAttribute` acrylic that lags while a window is dragged; window-vibrancy
  uses that one only below build 22523, which in practice means Windows 10. On Windows 11,
  Tauri's effect `color` does nothing, so any tint is ours to paint.
- **Mica** (`DWMSBT_MAINWINDOW`) shows the wallpaper only, blurred and tinted. Other windows never
  show through it. Mica Alt is Tauri's `Effect::Tabbed`.
- Both need a transparent window. Tauri's `transparent` is set when a window is created, while
  `set_effects` can change the effect at runtime. Tauri does not support effects on Linux ("Linux:
  Unsupported").
- **Linux** has no system material that Tauri can apply. A transparent GTK window shows what is
  behind it, and any blur comes from the compositor: KWin's blur effect (which a window requests),
  Hyprland's `decoration:blur` (which the user's own rules apply to any translucent window), and on
  GNOME only extensions such as Blur my Shell.

## Decisions

- **TA-D1: a Background option inside Atmosphere, not a fourth mode.** Atmosphere keeps its type,
  glass, lit edges, disc, wave seek and motion. Only the room under them changes. The new
  Background choice is **Album art** (today's room, the default), **Acrylic** or **Mica**. The
  change is made of tokens and flags only, so components still never branch on mode. Studio and
  Rack are unchanged.
  - Acrylic is the main option (the owner's choice). Mica ships beside it if the spike shows it
    costs nothing to keep: it takes the same path, with one more effect value.
  - On Linux the choice is **Album art** or **Translucent**, with the blur supplied by the desktop
    (TA-D10). Linux has no Mica equivalent.

- **TA-D2: platforms.** Windows 11 build 22523 or later (the system-backdrop API) and Linux. On
  Windows 10 and older Windows 11 builds the option is hidden (agreed by the owner). Windows ships
  first. The Linux half is done during the owner's planned Linux pass over the whole app, and
  until then Linux hides the option.

- **TA-D3: a Tint slider.** One slider sets how much of Atmosphere's room colour lies over the
  material. It shows 0–100 and maps onto an alpha between a floor and 95 %. The floor is the
  readability guarantee, so no setting can make text unreadable:
  - **Windows:** DWM tints the material itself, so the floor can sit low (to be set from the
    spike's screenshots; 20 % to start with).
  - **Linux:** the compositor may add no tint at all, so the floor starts at Atmosphere's
    structural scrim minimum (55 %, record §5.3) and can come down only if the Linux pass shows
    that it can. The blur and any noise or tint the compositor adds are the desktop's own settings
    (KWin's blur strength, Hyprland's blur config): the app inherits them and does not override
    them (owner, 2026-12-17). The slider sets only our tint.
  - **Tint colour:** the room colour that belongs to the accent source. When the cover tints the
    room (Dynamic color *Full*), the tint is the cover's backdrop wash (`--dyn-backdrop`) and
    glides on track changes like today's 1200 ms crossfade, so the room still follows the music.
    Otherwise it is the plain room colour (`--bg`: warm graphite, or warm paper in light).

- **TA-D4: accent sources, in Atmosphere and Studio.** Both modes take Dynamic color today (*Full*,
  *Accent* or *Off*, per mode look). The accent gains two sources:
  - **Cover:** today's behaviour, with *Full* (accent plus room wash) or *Accent* only.
  - **Custom:** the user picks a colour with an OKLCH hue + chroma picker (the Rack lamp's shape)
    plus a hex field.
  - **System:** follows the operating system's accent, live. On Windows that is the
    personalization accent (`UISettings::GetColorValue(UIColorType::Accent)`, followed through
    `ColorValuesChanged`). On Linux it is the desktop portal's `org.freedesktop.appearance`
    `accent-color` (GNOME 47+, KDE Plasma 6), read over D-Bus (zbus is already in the tree through
    `mpris-server`). The source is hidden when the portal reports no accent.
  - **OxiTide:** the brand accent (today's *Off*).
  - A custom or system colour is a *seed*: it runs through the same role derivation, gamut mapping
    and contrast clamps as a cover palette (`palette.rs`), so it cannot break text contrast. It
    gets `--on-accent` the same way.
  - Existing configs keep their look: `dynamic_color = "off"` loads as the OxiTide accent. The
    plan sets the exact keys.
  - The Rack keeps its lamp; a System lamp could follow later. TA-D4 does not depend on the
    material and can ship first.

- **TA-D5: contrast without seeing the background.** The app cannot read what is behind the window,
  so the contrast chain clamps the accent roles against a worst-case ground: the tint at its floor
  over the brightest backdrop for the dark theme (the darkest for light). On Windows that backdrop
  is DWM's own material tint, measured in the spike (over a white window and a black one). On
  Linux it is plain white or black, because the compositor may not tint. The tint's own colour is
  clamped as well: in the spike, a light cover wash at 45 % made the sidebar's muted labels all but
  vanish, so the cover's backdrop colour is darkened before it tints, the job Album art's 55 %
  scrim does.

- **TA-D6: the window and the theme.**
  - **Transparency is set when the window is created.** The main window is created transparent
    whenever Background is a material, in any mode (Studio and Rack paint their opaque ground over
    it), so switching modes never needs a restart. Switching between Album art and a material does
    need one (accepted by the owner, 2026-12-17). The row then says the change takes effect after a
    restart and offers *Restart now*. Switching between Acrylic and Mica is live (`set_effects`).
    If the spike shows that the restart is easy to avoid (TA-D9 q4), it goes.
  - To set transparency from `config.toml`, the main window gets `"create": false` in
    `tauri.conf.json` and is built in setup from its own config entry, before `titlebar::install`.
    The spike confirms that ordering.
  - **Theme:** the app's resolved theme sets the window's theme (DWM's immersive dark mode), so the
    material's tint matches the UI. It follows theme changes live.
  - **Inactive window:** DWM can swap the backdrop for a solid colour while the window is not
    focused (Mica does). Whatever Acrylic does, the tint must look finished on top of it; the spike
    records it.
  - **When the system draws no material:** with Windows' *Transparency effects* off, in battery
    saver, or under a Windows contrast theme, the room falls back to Album art, and to the
    forced-colours ground in a contrast theme, as now. The app reads `EnableTransparency`
    (HKCU `…\Themes\Personalize`) and follows changes to it. On Linux, a display without a
    compositor (X11 without one) falls back the same way.
  - **The mini player** is the same window and takes the material too.

- **TA-D7: tokens and layers.**
  - A new semantic token, `--canvas`, is the page ground (`body`, the app shell, the boot frame):
    `var(--bg)` everywhere, and `transparent` under a material. `--bg` keeps its other job as the
    solid room colour for fills and scrims (the now-playing mark, the sidebar tooltip, tree-row and
    artist-hero scrims, the disc art), so those still read as solid.
  - A new flag (`--flag-material`, mirrored on `appearance` as a JS flag). Under it, the cover
    backdrop unmounts (`appearance.backdropArt` is false), so the full-window 80 px blur and the
    per-track cover decode stop. A fixed tint layer under everything paints the TA-D3 tint.
  - **Floating glass is frosted over the room colour** (owner, 2026-12-22; spike findings 9 and
    10). Plain glass blur works only over an opaque room. Chromium paints a blurred copy of the
    content behind the glass over the original instead of replacing it; under a material the page is
    translucent, so the copy is translucent too and the sharp content shows through. CSS
    `backdrop-filter` also never sees DWM's backdrop, which is drawn below the webview. The fix is
    one more filter after the blur, an SVG filter that lays the room colour (`--bg`) under the
    copy: `backdrop-filter: blur(…) url(#…)`. The copy is then opaque and covers the original, and
    the glass looks as it does over Album art. Everything that floats over page content takes it:
    the floating panels (TA-D11), menus, toasts, dialogs, notices and flyouts. The desktop does not
    show through those surfaces (accepted by the owner).
    - Where an engine does not apply `url()` in `backdrop-filter`, the fallback is a near-opaque
      base (95 % of the room colour, blur kept). WebKitGTK is unchecked (TA-D10).
    - Tried in the test build and not chosen: the near-opaque base everywhere, a solid base, a
      queue card with the page cut out behind it so that only the material shows, and a mix of the
      last with frosting.
  - **The material still shows** in the page's open areas and behind the docked sidebar and the
    docked queue, which have no content behind them.
  - **No bar fade.** Fading the page out under the player bar (owner, 2026-12-20) is dropped: the
    frosted bar does not need it (owner, 2026-12-22).
  - **Grain becomes a setting** (owner, 2026-12-22), on or off. This replaces the Atmosphere
    record's §10.1 rule that the grain is never a user setting.
  - **The boot background is transparent under a material.** Setup paints the window and the
    webview with the opaque boot colour (`window::boot_background`) so the first frame never
    flashes white. In the spike that colour hid every material (a flat `#17120e`, or Chromium's dark
    `#121212` under `color-scheme: dark`). With a material configured, setup sets it fully
    transparent instead.
  - **First frame:** `index.html`'s first-frame script reads a mirrored `oxitide.material` from
    localStorage (like `oxitide.theme` / `.mode` / `.tone`) and leaves `--canvas` transparent, so a
    material window never flashes graphite. The config stays the source of truth. Tauri's
    `noRedirectionBitmap` guards against the white flash it warns of for transparent windows.
  - **Light theme:** the same, with the paper tint over DWM's light material.

- **TA-D8: performance.** This should cost less than Album art: no full-window blur and no cover
  decode per track, and DWM draws the material. A transparent WebView2 surface may still cost
  compositor time of its own, so it is measured, not assumed:
  - material variants of S5-atmosphere (scroll) and S11 (idle paused), plus a playing window,
    each against Album art;
  - drag and resize smoothness, checked by hand.
  - On Linux, WebKitGTK composites a translucent window every frame. That is measured in the Linux
    pass with the `/proc` metrics, since frame budgets are exempt there (T8-D3).

- **TA-D9: a Windows spike first** (a throwaway branch, not merged). Its questions:
  1. Do Acrylic and Mica cover the whole client area of our undecorated, shadowed window, with the
     rounded corners and the shadow intact? (Tauri points at a tao workaround for decorations and
     shadows.)
  2. Does the Snap Layouts overlay (`titlebar.rs`, a transparent native child over the maximize
     button) stay invisible over the material, and does Snap still open?
  3. Is there a white or graphite flash at creation? Do titlebar install and geometry restore
     still work with the window built in setup?
  4. Can a window created opaque become transparent later (webview `set_background_color` plus
     effects)? Does an always-transparent window cost anything in Studio or with Album art? Either
     answer could remove the restart.
  5. What does the material do when the window is inactive, maximized, snapped, moved across
     monitors with different DPI, or when the system turns transparency off?
  6. Are drag and resize smooth with Acrylic? (The 22523+ path should not lag; verify it.)
  7. Screenshots: tint at 20/45/70 %, grain on and off, dark and light, over a bright desktop and
     a dark one. The owner picks the grain, the slider's default and its floor from these.
  8. The TA-D8 numbers.

  The outcome is a note in `docs/superpowers/plans/notes/` with its **Status:** line.

- **TA-D10: Linux, in the owner's Linux pass.** A transparent GTK window and WebKitGTK webview,
  with blur requested where the compositor offers a way to ask: KWin's blur on Wayland and X11, and
  the `ext-background-effect-v1` Wayland protocol where a compositor supports it. Elsewhere the
  compositor's own rules apply (Hyprland, Blur my Shell). Either way the blur is the desktop's,
  with the user's own settings. The System accent reads the portal (TA-D4). That pass answers:
  how to reach the GTK and Wayland surface from Tauri, how to fall back on X11 without a
  compositor, what a translucent WebKitGTK window costs, and whether WebKitGTK applies `url()` in
  `backdrop-filter` (TA-D7; the near-opaque base if it does not).

- **TA-D11: one glass for the floating panels, with settings** (owner, 2026-12-22). The hover
  sidebar, the floating queue (the card and the narrow-window overlay) and the player bar take the
  same frosted glass. Today they differ, although all three use the same 18 px blur: the hover
  sidebar lays only a 5 % light wash over it (`--surface-1`), the player bar 66–86 % of the room
  colour (`--player-veil`), and the queue card 82 % (`--surface-float`). That is why the sidebar
  shows the page's colours and the queue barely does.
  - **Dim:** how much room colour lies over the blurred page in those panels. One value for all
    three, 55 % by default (owner, 2026-12-22).
  - **Blur:** the blur radius, 28 px by default (owner, 2026-12-22; 18 px today). It drives
    `--glass-blur`, so menus, dialogs and toasts follow it. They keep their own fills,
    because they are small and must stay readable.
  - **Bright covers are capped.** The panels' filter compresses the blurred page to at most mid grey
    (at least mid grey in light), so a white cover cannot wash out the text at a lower dim. In the
    worst case, muted text over a white cover, that gives a calculated contrast of about 3.8:1 at
    55 % and 3.2:1 at 45 %; today's queue card gives about 4.2:1 at 82 % without the cap. The plan
    sets the slider's floor from these numbers.
  - **Every look that has glass blur gets it** (owner, 2026-12-22). Today that is Atmosphere, light
    and dark, over Album art as well as a material. The recipe hangs on the glass tokens, so a later
    theme pack with glass gets it too. Studio and Rack have no glass blur (`--glass-blur: 0`) and
    stay as they are, without these settings. This changes Atmosphere's default look over Album art:
    a clearer queue, a darker hover sidebar and a softer blur.
  - The docked sidebar and the docked queue are not floating and keep `--surface-chrome`.
## Settings

In Look & feel (`SettingsSection`, Atmosphere):
- **Background:** Album art · Acrylic · Mica (Linux: Album art · Translucent), with the restart
  notice when it applies.
- **Tint:** the slider, shown only with a material.
- **Panel dim** (55 %) and **Blur** (28 px): sliders for the floating panels (TA-D11), shown with
  any Background.
- **Grain:** on or off.

In Atmosphere and Studio:
- **Accent color:** Cover · System · Custom · OxiTide.
- With Cover, the existing *Full* / *Accent* choice. With Custom, the picker.

All text goes through `t()` with translator notes. Acrylic and Mica are Microsoft's names, and the
note asks translators to use Windows' own localized terms. The rows get settings-search entries
(`lib/settingsIndex.ts`). New commands are listed in `generate_handler!` and classified
`NOT_EXPOSED` in the phone remote. `ui/design/DESIGN.md` and `ui/design/atmosphere/DESIGN.md`
(plus Studio's for TA-D4) are updated with the visual changes.

## Out of scope

- A material for Studio or the Rack.
- Windows 10's old acrylic.
- macOS.
- A separate choice for the mini player.
- A System colour for the Rack lamp.

## Release

A 2.1 candidate on `release/2.x`, not 2.0: 2.0.0-3 is in its smoke run and its scope is sources.
It is a feature, so it never goes on 1.x. TA-D4 can land before the material. The work is tokens
and flags, which carry into the post-V2 theme packs unchanged.

## Open questions (owner)

1. Grain's default over a material (the owner had it off in the test build).
2. The tint's floor and default (45 % in the test build).
3. Whether Mica ships beside Acrylic: decided after the spike (the owner leans towards offering it
   if it is cheap).
4. The accent row's shape: one *Accent color* row with the cover's *Full* / *Accent* as a sub-choice
   (proposed here), or *Dynamic color* kept as it is beside a new row.
5. The lowest dim and the blur range the sliders offer.
