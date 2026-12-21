# Settings: regrouped, with pictures

**Status:** Approved by the owner on a clickable mock (2026-12-21). Two pull requests into `release/2.x`: the
moves (SP-D1 to SP-D7), then the pictures (SP-D8 to SP-D16). SP-D12 to SP-D16 are the owner's notes from the first
look in the app (2026-12-21).

Settings has about 90 options. The owner asked for two things: small pictures on the options they suit, as the
sidebar record has, and a look at where the options sit (their example: TIDAL Connect belongs under Connections).

## 1. Where options live

| # | Decision | Why |
|---|---|---|
| SP-D1 | **TIDAL Connect's card moves to Connections** (it was TC-D9's Settings → Playback). The device list stays in Playback → Output, with a "TIDAL Connect settings" link under it. | The card is about a connection; choosing where the sound plays is still an output choice. |
| SP-D2 | **"Typography & layout" is split**: Language & text, Window layout, Track lists, Covers & records. Language joins the text settings. | It held 11 unrelated rows, and its length stretched the "Look & feel" rows beside it. |
| SP-D3 | **Quality badge moves to Appearance → Track lists.** | It only changes how things look. V2-D38 had left it alone in a "Streaming" card. |
| SP-D4 | **The Content tab goes.** Its three switches are Playback's Filters & labels card. The long notice becomes one line under the heading. "Settings → Content" in the hidden-track message becomes "Settings → Playback". | A tab for three switches. They apply to every source, and they decide what plays. |
| SP-D5 | **Autoplay joins Crossfade** in Playback → Between tracks. Autoplay comes first, above the "Not applied while casting" line. | Both say what happens when a track ends. A cast leaves out the crossfade, but Autoplay's appends are mirrored. |
| SP-D6 | **Discord joins Last.fm and ListenBrainz** in Connections → Sharing. | All three show others what you play. |
| SP-D7 | **Media controls moves to System**, in the hotkeys card (Media keys & hotkeys). | Media keys and global hotkeys are the same thing to a user. |

The tabs are Sources, Appearance, Playback, Connections, Storage and System. No setting, command or `config.toml`
key changes, and every row keeps its search id.

## 2. Pictures

| # | Decision | Why |
|---|---|---|
| SP-D8 | **Only options a picture explains get one:** Mode, Tone, Dynamic color, Window layout (player bar, queue, hover, Home search), Track lists (density, separators, quality badge), Cover shape, ReplayGain, Crossfade. | A port or a log has nothing to show. |
| SP-D9 | **Two forms.** Picture tiles, where each option is its own picture, and one preview beside the controls that change it. | Two patterns keep the page calm. Options that act on one thing share its picture. |
| SP-D10 | **Drawn from the semantic tokens,** with bars in place of text, and hidden from assistive technology. The help text a picture replaces stays for screen readers. | They follow the theme, mode and cover colour, and need no translation. |
| SP-D11 | **Crossfade shows two tracks and one seam.** | The first mock had a third segment, for "Keep albums gapless"; the owner read it as a mistake. |
| SP-D12 | **The search field sits at the top right, and the greeting goes** from the small window. The row's help text says "at the top of Home". | That is where Home has it; the greeting read as a second field. |
| SP-D13 | **The part a setting changes turns to the accent colour for a moment** (asked for on the search field; the player bar and queue do the same). | It shows where to look. |
| SP-D14 | **"Expand panels on hover" is acted out:** the sidebar closes to its rail, and a pointer opens it and then the queue. Once when turned on, and again with the pointer over the picture. | A still picture of an open panel did not explain it. |
| SP-D15 | **Cover shape shows Now Playing,** with the lyrics and the player bar. | A bare disc did not say which page it is on. |
| SP-D16 | **Sliders use the room in their row,** and the equalizer's faders are wider. | They were a fixed 125px in any card, and the faders 14px. |

AutoMix styles have no picture until AutoMix2 settles them.

## 3. Later

- **"Block AI-generated content" may go.** TIDAL said (2026-11-24) that it removes fully AI-generated music from
  2026-12-09, to finish by the end of the year. Once that is done, one pull request can remove the switch, the AI
  label and the background lookups that fetch it. Until then the switch stays.
- **Dynamic color's Full and Accent-only are nearly the same.** Full adds the cover's tertiary colour, which only
  the quality labels and the ring on Now Playing's record use. Either Full does more, or one of them goes.
