# Translucent window spike (TA-D9)

**Status:** in progress. The agent ran the Windows half on 2026-12-20. The owner chose the floating
glass and the tint in the test build on 2026-12-22 (findings 10 to 14). The same day the restart
question was settled: the window turns see-through live (15). On 2026-12-23 the plan's phase 0
measured the materials, the unfocused window and Windows' own switches (17 to 20). The hands-on checks
are open (Open, below).

- Spec: `docs/superpowers/specs/2026-12-17-oxitide-translucent-atmosphere-design.md`, TA-D9.
- Branch: `spike/translucent-window`, local only and never merged (`1d06a168` to `5457a31f`), on
  `release/2.x` at `9b04fecc`, with `cc5d68fe` merged in on 2026-12-22 for the Settings card.
- Machine: Windows 11 build 26300, transparency effects on, energy saver off. Debug build, Atmosphere,
  dark theme, preview identity.
- Screenshots stayed on the owner's machine. They show the owner's library, so they are not in the
  repo.

## What the spike adds

- The main window is created transparent (`tauri.conf.json`).
- `spike_set_material(kind, dark)` sets the window theme, then the window background, then the
  effect (`acrylic`, `mica`, `tabbed`, or none).
- Since 2026-12-22: Glass as a mode in the real Settings, and the window created opaque (findings 15
  and 16).
- A test panel (Ctrl+Alt+M) controls the material, the tint (0–95 %, room or cover wash) and the
  grain. The look is kept in localStorage, which the first-frame script reads.
- With a material on, the backdrop loads no cover.
- Later: the floating panels' shared glass, with dim and blur sliders (findings 10 and 11), and the
  tuned, vivid and glow cover tints (finding 13).

## Findings

1. **The boot background hid every material.** Setup paints the window and the webview with the
   opaque boot colour (`window::boot_background`), so the first frame never flashes white. With it
   in place, every material came out as a flat fill: `#17120e`, or Chromium's dark default
   `#121212` while the root has `color-scheme: dark`. Clearing it to fully transparent
   (`set_background_color`, alpha 0) shows the material at once. → TA-D7.
2. **Acrylic draws** (Windows 11's system-backdrop path). Measured on an empty 800 × 60 strip of
   the page, the luminance spread was 0 (a flat fill) before the fix. After it: 15.7 at 0 % tint,
   12.5 at 20 %, 8.6 at 45 % and 4.7 at 70 %. The blur of what is behind still shows at 45 % and
   has faded by 70 %. Mean luminance: 67 / 58 / 45 / 34.
3. **Windows' dark Acrylic is lighter than Atmosphere's room** (a mean of 67 at 0 % tint). The tint
   therefore carries the text contrast, and the slider needs its floor (TA-D3).
4. **An unclamped cover wash fails.** At 45 % with a light cover wash (mean 97), the sidebar's muted
   labels all but vanish. The cover's backdrop colour has to be clamped dark before it tints
   (TA-D5). On Album art, the 55 % scrim does that job.
5. **Mica and Mica Alt draw** with the same fix. They are flat over the strip (spread 0), as
   expected from a wallpaper-only material. Mica took the wallpaper's blue at 0 %; Mica Alt is
   darker, close to teal-black.
6. **Switching is live** between none, Acrylic, Mica and Mica Alt (`set_effects` plus the background
   colour), with no restart, on a window that was created transparent.
7. **Chrome:** the caption buttons draw cleanly over the material, the Snap Layouts overlay leaves no
   box over the maximize button, and the rounded corners stay.
8. **Scripted captures:** a synthetic Alt tap, used to take the foreground, left WebView2's DevTools
   endpoint blocked until the session was dropped. Attaching to the foreground thread works instead.
   This matters only for scripted perf or screenshot runs.
9. **Floating glass shows the content under it sharp** (owner report, 2026-12-20; examined on the
   running spike). Under Acrylic, the floating queue card showed the track list's Quality column
   ("44.1 kHz 16-bit") and its hearts sharp through its glass, and so did the player bar. It is not
   a CSS or GPU fault: `backdrop-filter: blur(18px)` computes, no ancestor makes a backdrop root,
   and GPU compositing is on (WebView2 157.0.4341.60). Three test boxes, white text under a
   `blur(8px)` overlay:
   - **A**, straight on the see-through page: the text stays readable, with a halo.
   - **B**, in its own layer (`opacity: 0.999`) over see-through pixels only: fully sharp, with a
     glow.
   - **C**, on an opaque background: an unreadable smudge, the normal look.

   Chromium paints the blurred copy over the original, not in its place. Over an opaque room the
   copy is opaque and hides the original. Under a material it is translucent, so the original shows
   through. No blur setting fixes this. → TA-D7.
10. **An SVG filter after the blur gives real frosting** (2026-12-22). `backdrop-filter: blur(18px)
    url(#frost)`, where the filter merges the blurred copy over a flood of the room colour, makes
    the copy opaque, so it covers the original. The largest brightness step between neighbouring
    pixels behind a test card, in the running WebView2 157 window, fell from 44 to 2 (of 255). In
    headless Chromium, behind text: 43 plain, 5 with a 95 % base, 1 frosted. The owner compared it
    with the near-opaque and solid bases, a queue card with the page cut out behind it, and a mix of
    cut-out and frosting (which left dark blobs round small text), and chose frosted.
11. **One recipe for the floating panels** (owner, 2026-12-22): the hover sidebar, the queue and the
    player bar share the glass, the dim and the blur radius. The filter also caps bright covers at
    mid grey. A 2.5 s page scroll with all three open, in the debug build at 144 Hz: p95 7.1 ms and
    p99 7.2 ms at 18 px, at 40 px (p99 7.1) and with the old glass. That is a quick check, not a
    corpus: the harness has not run on this glass. The owner set the defaults to 55 % dim and 28 px,
    for every look with glass blur, Album art included. → TA-D11.
12. **The tint hides the desktop in step with its alpha** (from finding 2's numbers): the spread at
    20, 45 and 70 % is 80, 55 and 30 % of the spread at 0 %. The blur radius does not change. A page
    can only draw over DWM's material, not blend with it, so colour always costs some of the view.
13. **The cover tint is tuned, with a vivid variant** (owner, 2026-12-22). The plain mean fails on
    bright covers, and more tint makes it worse. Muted text, dark theme, calculated over Acrylic's
    average (67) with the sidebar's 5 % light wash:

    | Tint alpha | Room | Plain mean, white cover | Tuned | Vivid |
    |---|---|---|---|---|
    | 0 % | 3.3 | 3.3 | 3.3 | 3.3 |
    | 15 % | 3.7 | – | 3.5–3.6 | 3.3–3.5 |
    | 45 % | 4.5 | 1.1 | 4.1–4.2 | 4.0–4.4 |
    | 80 % | 5.7 | – | 4.9–5.0 | – |

    Vivid keeps about 2.5 times the colour of tuned at 15 % and 1.6 times at 45 %, averaged over eight
    hues. A third variant gathered the colour at two corners and left the middle clear (Glow); it was
    not chosen. The owner set the slider's scale (0–100 for 0–80 % alpha) and the defaults. → TA-D3.
14. **The bright-cover cap changed the covers' colours.** Its curve (`0 .42 .5` per channel, after
    `saturate(1.6)`) has a knee, so bright channels end up nearly equal: calculated hue shifts of 39°
    for an orange cover (olive), 32° for sky blue (teal) and 15° for gold, and a pink one lost most of
    its colour. A straight `0 .5` keeps the shift within 7°, leaves the white-cover contrast as it was
    (3.8:1 at 55 % dim) and raises it over coloured covers (orange 4.3 to 5.2). Panels over bright
    covers are a little darker for it. → TA-D11.
15. **A window created opaque turns see-through live (q4), in about 1 ms** (2026-12-22). A small test
    program with the app's crate versions, an undecorated and shadowed window, and a black and white
    striped window behind it. Mean and spread of the luminance of a strip, read from the screen:

    | Step | Mean | Spread |
    |---|---|---|
    | Created opaque | 18.8 | 0.0 |
    | Acrylic with a clear background only | 0.0 | 0.0 |
    | Acrylic, with `DwmEnableBlurBehindWindow` as well | 95.9 | 29.4 |
    | Mica | 32.6 | 0.2 |
    | Back to solid, even with a see-through page | 18.8 | 0.0 |
    | Created transparent, Acrylic (for comparison) | 95.9 | 29.4 |

    Five rounds gave the same numbers each time (0.5–1.4 ms a switch), and it held after a resize.
    Rebuilding only the window and its webview took 92–121 ms with an empty page. The spike's app now
    creates its window with `transparent: false` and does the same: an empty strip of Settings read a
    mean of 81–85 in Glass (tint 0, no grain) and 4 in Studio Black, back and forth. → TA-D6.
    The striped window also shows that Acrylic can be brighter than the average in finding 2: about
    96 over half white and half black.
16. **Opening rows smoothly needs the page to be quiet** (Settings, a mode change, 144 Hz, the
    front end's production build). The rows themselves are cheap. What cost frames was the
    `--dyn-*` fade on the root: 36 steps over 1200 ms, each restyling all ~1,000 elements in about
    20 ms. With the fade and the palette's write held until the rows have settled, and the rows
    starting 50 ms after the change, the frame time over seven mode changes went from a median of
    7.2 and a p95 of 27.1 ms to 7.0 and 12.1 ms. → Settings.

Findings 17 to 20 come from a small test program (2026-12-23, the app's crate versions): an undecorated
window, created opaque and switched live, over a plain window of a known grey. Luminance of a strip
read from the screen, no tint, 0 to 255.

17. **The dark mode attribute alone sets the material's theme.** Writing
    `DWMWA_USE_IMMERSIVE_DARK_MODE` took Acrylic from 100 to 181 and back, and the page went on seeing
    the system's theme. `window.set_theme(light)` made the page see "light" on a dark system, so the
    System theme would stop following Windows. After a `WM_SETTINGCHANGE` the material was dark again:
    tao writes the system's theme back. → TA-D6.
18. **A window that is not focused loses the material.** Windows paints it one flat colour (spread 0):
    84 for dark Acrylic, 211 for light, 32 and 243 for Mica. When the frame is painted as active
    (`WM_NCACTIVATE` with 1), the material stays, spread 12, although the window never had the focus.
    Mica looks nearly the same either way on this wallpaper. → TA-D6.
19. **Acrylic is a straight line over what is behind it.** Dark: 54 + 0.36 × behind (54 over black, 100
    over mid grey, 146 over white). Light: 135 + 0.36 × behind (135, 181, 227). Mica does not depend on
    it (32 and 244 here). Finding 2's average of 67 therefore means a dark desktop, about 36 of 255, and
    light Acrylic reads 148 over the same one. Calculated contrast there:

    | Theme | Tint alpha | Main text | Small muted text |
    |---|---|---|---|
    | Dark | 0 / 20 / 40 % | 8.4 / 9.8 / 11.3 | 3.3 / 3.8 / 4.4 |
    | Light | 0 / 20 / 40 % | 5.2 / 6.5 / 8.1 | 2.1 / 2.6 / 3.2 |

    The light theme needs more tint than the dark one: about 50 % alpha for the muted text to reach
    what dark has at 20 %. A cover's light accent (L 0.24 at most) is at 5.0:1 or more.
20. **The app hears Windows' switches at once.** `UISettings` reported transparency effects off and on
    in the same millisecond as the change (`AdvancedEffectsEnabledChanged`, and `ColorValuesChanged` with
    it), and the system accent is readable. The test changed the registry value and sent the usual
    broadcast; Acrylic went on drawing, so what DWM does after the real switch in Windows' Settings is
    still to be seen. `EnergySaverStatusChanged` registers, but this PC has no energy saver to try. → TA-D6.

21. **Staying see-through without the focus costs the compositor very little** (P-10, 2026-12-23). The same
    test program, a 1200 x 800 window over a 1400 x 980 one, at 2560 x 1440 and 144 Hz on a Radeon RX
    9070 XT, never focused. `dwm.exe`'s GPU use in percent of the card, three interleaved rounds of 1.7 s:

    | Behind the window / the window's page | Solid | Flat (Windows' own) | See-through |
    |---|---|---|---|
    | Still / still | 0.6, 0.7, 1.0 | 0.6, 0.7, 1.3 | 0.7, 0.7, 0.7 |
    | Still / one spinning disc | 1.3, 1.3, 1.4 | 1.4, 1.4, 1.5 | 1.4, 1.4, 1.7 |
    | Moving / one spinning disc | 1.5, 1.5, 1.5 | 1.7, 1.7, 1.8 | 2.0, 2.0, 2.0 |

    With still content behind it there is no clear difference. With content that changes at every frame it
    costs about 0.3 points more than the flat colour. `dwm.exe`'s CPU fell from round to round in every
    state (17 to 2 % of a core) and shows no difference beyond that noise. Not measured: a real game
    running, other cards, a larger window. → P-10.

22. **Halving every channel made the panels too dark** (owner, 2026-12-23, trying phase 1). The line of
    finding 14 also halves a page that is dark already: over a page of (95, 85, 50) the queue came out
    at (48, 40, 15) with the dim at its lowest, 10 %. The hold is now black over the copy, half as
    opaque as the copy is bright. Calculated, with a headless Chromium render within 1 of 255 on six
    colours:

    | Behind | Dim | Halved | Held | Muted text |
    |---|---|---|---|---|
    | that page | 10 % | 48, 40, 15 | 78, 66, 23 | 5.6 → 3.8 |
    | that page | 55 % | 35, 29, 14 | 51, 42, 19 | 6.4 → 5.5 |
    | white | 55 % | 70, 67, 65 | the same | 3.8 |
    | orange | 55 % | 70, 39, 8 | 94, 52, 8 | 5.2 → 4.1 |
    | the worst colour | 55 % | white | bright green | 3.8 → 3.6 |

    → TA-D11.

23. **Over a material the room colour made the panels too dark** (owner, 2026-12-23, trying phase 2: "a
    little weird being so dark"). The frost laid it under the copy and Panel dim laid it on top, so an
    empty panel was grey 19 to 20 at any dim, beside a page at 54 to 58. Shown live in the running app
    and as a mock: *Lighter* (the material's grey under the copy, the dim as before), *Matched* (a shade
    of the glass in the dim too) and *Matched* with the desktop showing through the docked bar. The owner
    chose Matched, and 40 % for the dim. Calculated for Acrylic at its default tint (page 54), with a
    headless Chromium render within 1 of 255 on twelve colours:

    | Dim | Empty panel, before → after | White cover behind | Muted text on it |
    |---|---|---|---|
    | 10 % | 20 → 52 | 117 → 90 | 1.8 → 2.6 |
    | 40 % | 19 → 46 | 84 → 72 | 2.9 → 3.5 |
    | 90 % | 19 → 37 | 30 → 41 | 6.4 → 5.6 |

    The worst colour behind a panel gives 2.7:1 at 40 %, as before (bright green then, magenta now).
    → TA-D7, TA-D11.

## Perf (q8), 2026-12-20

The spike's release build (`b959f907`, `app:build:perf`), preview identity,
`run-corpus.ps1 -Scenarios S5-atmosphere,S11 -Runs 3`. Every other window was minimized, so the app
opened over the bare desktop with nothing covering it.

- **Album art:** corpus `20261220-202640`, `check.mjs` exit 1. The one failure is S5-atmosphere's
  `frame_p99_ms` worst run, 34.8 ms against the 33 ms budget.
- **Acrylic, 45 % tint:** corpus `20261220-204702`, `check.mjs` exit 0.

| | S5 webview CPU (median) | S5 app CPU | S5 p95 / p99, full scroll | S11 app / webview CPU |
|---|---|---|---|---|
| Album art | 21.0 % | 1.4 % | 7.1–7.2 / 20.9 ms | 0.7 / 0.4 % |
| Acrylic 45 % | 17.6 % | 0.9 % | 7.1–7.2 / 20.9 ms | 0.7 / 0.4 % |

- **Idle (S11) is identical.**
- **Over the full scroll, Acrylic draws as smoothly as Album art.** The last sample window of each run
  holds about 1,340 frames in both cases (p50 6.9 ms, which is 144 Hz). Acrylic costs about 16 %
  less webview CPU, plausibly because the full-window 80 px cover blur is gone.
- **The 13.8 ms p95 in Acrylic's `metrics.txt`** comes from the first ~5 s window of two of the three
  runs (the start of the scroll). Album art's p99 failure is likewise one run's early window. Both
  are within this machine's history: S5-atmosphere p99 read 34.7 and 41.7 ms in November corpora.
- **Not measured:** DWM's own work for the material (`dwm.exe` is outside the harness), and whether
  the window was active during the runs. An inactive Acrylic window may show its solid fallback.
- **q4b stays open:** both corpora ran on a window created transparent, so neither is an opaque
  baseline.

## Open

- [ ] q2: the Snap Layouts flyout opens when hovering the maximize button (owner).
- [ ] q3: the creation flash, once the boot background is transparent at setup when a material is
      configured.
- [x] q4: can a window created *opaque* become transparent later? Yes, live and back, in about 1 ms, so
      there is no restart (finding 15).
- [x] q4b: what an always-transparent window costs without a material: no longer needed, since the
      window is transparent only while Glass is on.
- [ ] q5: the inactive look is measured (finding 18); how the owner finds it, by hand,
      plus maximized, snapped, a DPI change, and transparency effects off.
- [ ] q6: drag and resize smoothness with Acrylic (owner, by hand).
- [x] q7, the tint: no floor, 0–100 for 0–80 % alpha, Acrylic 25 and Mica 55, tint colours Room, Cover
      and Cover (vivid) (owner, in the test build, dark theme, 2026-12-22).
- [x] q7, the rest: the lowest dim is 10 %, and grain is on by default (owner, in the test build,
      dark theme, 2026-12-22).
- [x] q8: S5-atmosphere and S11, Album art against Acrylic 45 % (corpora `20261220-202640`, exit 1,
      and `20261220-204702`, exit 0; Perf, above). DWM's own cost and an active-window run are not
      covered.
- [ ] The light theme, including the cover tints' ranges.
- [x] Floating glass under a material: frosted, one recipe for every floating panel, no bar fade
      (owner, in the test build, 2026-12-22).
- [x] The shared glass over Album art as well: yes, at 55 % dim and 28 px (owner, 2026-12-22).
- [ ] A perf corpus on the frosted glass (S5-atmosphere with the queue card open).
