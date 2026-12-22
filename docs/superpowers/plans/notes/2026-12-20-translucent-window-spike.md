# Translucent window spike (TA-D9)

**Status:** in progress. The agent ran the Windows half on 2026-12-20. The owner chose the floating
glass in the test build on 2026-12-22 (findings 10 and 11). The hands-on checks are still open
(Open, below).

- Spec: `docs/superpowers/specs/2026-12-17-oxitide-translucent-atmosphere-design.md`, TA-D9.
- Branch: `spike/translucent-window`, local only and never merged (`1d06a168` to `46e1bc26`), on
  `release/2.x` at `9b04fecc`.
- Machine: Windows 11 build 26300, transparency effects on, energy saver off. Debug build, Atmosphere,
  dark theme, preview identity.
- Screenshots stayed on the owner's machine. They show the owner's library, so they are not in the
  repo.

## What the spike adds

- The main window is created transparent (`tauri.conf.json`).
- `spike_set_material(kind, dark)` sets the window theme, then the window background, then the
  effect (`acrylic`, `mica`, `tabbed`, or none).
- A test panel (Ctrl+Alt+M) controls the material, the tint (0–95 %, room or cover wash) and the
  grain. The look is kept in localStorage, which the first-frame script reads.
- With a material on, the backdrop loads no cover.
- Later: the floating panels' shared glass, with dim and blur sliders (findings 10 and 11).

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
- [ ] q4: can a window created *opaque* become transparent later? This decides the restart. It needs
      a build with `transparent: false`.
- [ ] q4b: what an always-transparent window costs without a material (perf).
- [ ] q5: the inactive look (not captured: OBS started, so the agent stopped taking the foreground),
      plus maximized, snapped, a DPI change, and transparency effects off.
- [ ] q6: drag and resize smoothness with Acrylic (owner, by hand).
- [ ] q7: the tint's floor and default, the dim's floor, and the grain's default (owner, from the
      panel).
- [x] q8: S5-atmosphere and S11, Album art against Acrylic 45 % (corpora `20261220-202640`, exit 1,
      and `20261220-204702`, exit 0; Perf, above). DWM's own cost and an active-window run are not
      covered.
- [ ] The light theme.
- [x] Floating glass under a material: frosted, one recipe for every floating panel, no bar fade
      (owner, in the test build, 2026-12-22).
- [x] The shared glass over Album art as well: yes, at 55 % dim and 28 px (owner, 2026-12-22).
- [ ] A perf corpus on the frosted glass (S5-atmosphere with the queue card open).
