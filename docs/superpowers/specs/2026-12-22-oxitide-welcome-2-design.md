# Welcome to OxiTide 2.0

**Status:** Approved by the owner on a clickable mock (2026-12-21, five designs, four rounds of the chosen one).
Built on `v2/welcome` (off `release/2.x`); WL-D14 to WL-D17 come from a review of the built screen (2026-12-22). Owner smoke: `docs/superpowers/plans/notes/2026-12-22-welcome-2-smoke.md`.

After the update to a new major, 1.2.0's update flow opened the What's new sheet with the greeting in its title
(UF-D14). 2.0 is large enough for more than a list: a screen that shows what is new, and how to do it.

| # | Decision | Whose |
|---|---|---|
| WL-D1 | **The whole window, not a dialog over it.** A stack of record sleeves, one per feature, laid out as History's album fan. The first mock (a dialog with icon cards) "does not fit in with the rest of the app at all". | Owner |
| WL-D2 | **A click or Enter opens a feature; pointing only brings its sleeve forward.** "Show me around" goes through all of them and ends with Get started. Close leaves at any time. | Owner |
| WL-D3 | **A feature's page lights its part of the app at its real place** (the sidebar, the output menu over the player bar, Local's card) with the steps beside it, one lit at a time like lyrics, and one line from the lit step to the part, ending in an arrow. What is lit works, on made-up contents that are kept nowhere. | Owner |
| WL-D4 | **"Try it" on every page** closes the screen and goes to the real place: Settings at the music folders, Arrange sidebar, the output menu, the dialog for a new OxiTide playlist. Without a loaded track the player bar has no quality badge, so TIDAL Connect goes to Settings → Playback → Output, which lists the same devices. | Owner; the fallback is mine |
| WL-D5 | **A record out of its sleeve means "this page is open"**, as the sidebar's record means "now playing". None on the start, pointed at or not. In a page the stack is small, in the corner, and only the open feature's record is out; pointing at another sleeve lifts it and says "Go to …". | Owner |
| WL-D6 | **The names sit in a row of their own**, not under their sleeves, so six fit. In a narrow window they wrap and the stack shrinks (down to the 720 × 520 minimum). | Owner |
| WL-D7 | **The room takes the colour of the sleeve in front**, with the app's 1.2 s glide. The pointer rests 0.28 s on a sleeve first, so a sweep starts one glide at most, and the new colour fades in over the old one, so the room never darkens in between. | Owner; the two details are mine |
| WL-D8 | **TIDAL Connect's page opens with the output menu already open.** Its first step says what opened it ("The quality badge in the player bar opens the output menu."), since "Click the quality badge" would close it. Only what works is lit: the menu's Connect part, the badge and the cast's chip. The streaming qualities, Output settings, the transport and the minimize icon are dimmed. A speaker "casts", and Stop ends it. Stop, like closing the menu, lights the first step again: the way back in is the badge. | Owner; the wording is mine |
| WL-D9 | **Always the dark Atmosphere look, in every mode.** In Hi-Fi Rack the pages show the sidebar and player bar of the other modes; "try it" shows only where Rack has the place (music folders, a new playlist). The other two pages say where that part is instead: "Hi-Fi Rack has no sidebar. This works in the Atmosphere and Studio modes." and "Hi-Fi Rack has no quality badge. Pick a speaker in Settings → Playback → Output instead." (Rack casts too; the devices are listed there.) A Rack version may follow. | Owner; hiding the two buttons and the wording are mine |
| WL-D10 | **Only a major version gets such a screen**, and each major its own: a later one without a screen keeps the sheet's greeting (`WELCOME_MAJOR`). Release notes open over it. | Owner |
| WL-D11 | **Settings → System → Updates → "What's new in 2.0" opens it again.** The owner said "Settings → About"; there is no About, and the version and its release notes are in Updates. Its title stays "Welcome to OxiTide 2.0" in 2.1 and later. | Owner; the place is mine |
| WL-D18 | **Closing it says where to find it again**, because it opens by itself only once: the app's toast "Find this again in Settings → System → Updates." Not when it was opened from there. After "Make a playlist" the toast waits until that dialog is closed: it would fade while the user types, and a click on it would close the dialog. | Owner; the two exceptions are the review's and mine |
| WL-D12 | **It waits for the app.** The login, setup and the mini player come first. Its notes count as seen only once it shows, so closing OxiTide before keeps it for the next start. | Mine |
| WL-D13 | **Tag editor and Mixes are blank sleeves at the back** until their pages are settled; both need a page and art before 2.0 ships. A test fails for a release version while one is blank (`geometry.test.ts`). | Owner; the test is mine |
| WL-D14 | **A page plays its steps one after another**, from the first: the next one 1.5 s after the last was acted out, and at least 3.2 s after it was lit. A click or a key stops it for good on that page. Never with reduced motion. | Owner; the times are mine |
| WL-D15 | **Muted text keeps 4.5:1 everywhere.** Each sleeve gives the room a share of its light (`room` in `features.ts`), least for the pale one. Measured on the pixels behind every text at 720 × 520, 1280 × 800 and 1920 × 1080. The waiting steps went from 50% to 60%, which passes too. | Owner |
| WL-D16 | **Doing a step by hand lights it**, and the line goes to what was touched: the row moved, the eye clicked, Stacked or Switcher. The line stays on its part while things move or scroll, and goes away while its part or its step is scrolled out of sight. | Owner |
| WL-D17 | **Back is this screen's**: the mouse's Back button and Alt+Left lead to All features, and do nothing on the start. Behind any open dialog the app no longer turns its page on them. | Owner; the other dialogs are mine |

Left for later: whether the last page recaps all four places in the app; the first-run notice about the converted
data, whose 12 seconds must start only after this screen closes.
