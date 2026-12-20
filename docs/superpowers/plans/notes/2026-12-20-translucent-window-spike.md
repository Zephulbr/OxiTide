# Translucent window spike (TA-D9)

**Status:** in progress. The agent ran the Windows half on 2026-12-20. The owner's hands-on checks
and the perf runs are still open (Open, below).

- Spec: `docs/superpowers/specs/2026-12-17-oxitide-translucent-atmosphere-design.md`, TA-D9.
- Branch: `spike/translucent-window`, local only and never merged (`1d06a168`, `b959f907`), on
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
- [ ] q7: the grain, and the tint's floor and default (owner, from the panel).
- [ ] q8: S5-atmosphere and S11 with a material against Album art, on a release build, while the PC
      is otherwise idle.
- [ ] The light theme.
