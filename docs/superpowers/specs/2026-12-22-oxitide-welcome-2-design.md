# Welcome to OxiTide 2.0

**Status:** Approved by the owner on a clickable mock (2026-12-21, five designs, four rounds of the chosen one).
Built on `v2/welcome` (off `release/2.x`). Owner smoke: `docs/superpowers/plans/notes/2026-12-22-welcome-2-smoke.md`.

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
| WL-D8 | **TIDAL Connect's page opens with the output menu already open**, on its second step. Only the menu's Connect part is lit. A speaker there "casts", and Stop ends it. | Owner |
| WL-D9 | **Always the dark Atmosphere look, in every mode.** In Hi-Fi Rack the pages show the sidebar and player bar of the other modes; "try it" shows only where Rack has the place (music folders, a new playlist). A Rack version may follow. | Owner; hiding the two buttons is mine |
| WL-D10 | **Only a major version gets such a screen**, and each major its own: a later one without a screen keeps the sheet's greeting (`WELCOME_MAJOR`). Release notes open over it. | Owner |
| WL-D11 | **Settings → System → Updates → "What's new in 2.0" opens it again.** The owner said "Settings → About"; there is no About, and the version and its release notes are in Updates. | Owner; the place is mine |
| WL-D12 | **It waits for the app.** The login, setup and the mini player come first. Its notes count as seen only once it shows, so closing OxiTide before keeps it for the next start. | Mine |
| WL-D13 | **Tag editor and Mixes are blank sleeves at the back** until their pages are settled; both need a page and art before 2.0 ships. | Owner |

Left for later: whether the last page recaps all four places in the app; the first-run notice about the converted
data, whose 12 seconds must start only after this screen closes.
