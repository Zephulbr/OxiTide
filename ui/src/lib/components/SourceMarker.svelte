<script lang="ts">
  import { cubicInOut, cubicOut } from "svelte/easing";
  import { appearance } from "../appearance.svelte";
  import type { SourceMarker } from "../sourceStatus";
  import Icon, { type IconName } from "./Icon.svelte";
  import NowPlayingMark from "./NowPlayingMark.svelte";

  /// A source's marker slot in the sidebar (spec 2026-12-09 sidebar sources, SB-D6): the
  /// now-playing record while the current track comes from the source (turning while playback
  /// runs, still when paused), a ring that fills clockwise while the source works, a flat
  /// `--warning` dot when it needs the user, a `--danger` dot when it failed, and nothing at
  /// rest. Where the source's icon is given (Stacked, the flyout, Arrange) the icon shows at
  /// rest, and while the source plays it takes the accent in place of the record; the ring and
  /// the dots still take its place. `sourceStatus` decides which. No source colours and no glow (AR-1). It is
  /// decorative: the row or key around it names the source and its state.
  let {
    marker,
    progress = null,
    running = false,
    icon = null,
    small = false,
  }: {
    /// Under a rail key's logo (2026-12-17): a 12px box and a 10px ring.
    small?: boolean;
    marker: SourceMarker;
    /// The source's icon, shown while the marker is "none" (the state glyphs take its place).
    icon?: IconName | null;
    /// The work's progress (0 to 1); null while its size is not known.
    progress?: number | null;
    /// Playback is running (the record turns).
    running?: boolean;
  } = $props();

  /// While the size of the work is not known the ring holds a steady part-fill.
  const UNKNOWN = 0.3;

  /// A marker comes in after the name has started to move (the Switcher's push): it fades in
  /// over 150 ms while it rises 5px and grows from 0.8, 80 ms late. Without nav motion (Studio,
  /// reduced motion) it is simply there.
  function appear(_node: Element) {
    if (!appearance.navMotion) return { duration: 0 };
    return {
      delay: 80,
      duration: 260,
      css: (step: number) => {
        const moved = cubicInOut(step);
        const opacity = cubicOut(Math.min(1, (step * 260) / 150));
        return `opacity: ${opacity}; transform: translateY(${(1 - moved) * 5}px) scale(${0.8 + 0.2 * moved})`;
      },
    };
  }

  /// A marker that leaves fades out over 150 ms in place.
  function vanish(_node: Element) {
    if (!appearance.navMotion) return { duration: 0 };
    return { duration: 150, easing: cubicOut, css: (step: number) => `opacity: ${step}` };
  }
</script>

<span class="marker" class:glide={appearance.navMotion} class:small data-marker={marker} aria-hidden="true">
  {#if icon && (marker === "none" || marker === "playing")}
    <!-- The icon stays put while the source plays, so it is still found at a glance; it takes
         the accent instead of giving way to the record (owner, 2026-12-16). -->
    <span class="glyph icon" class:playing={marker === "playing"} in:appear out:vanish><Icon name={icon} size={18} /></span>
  {:else if marker === "playing"}
    <span class="glyph" in:appear out:vanish><NowPlayingMark playing={running} size={16} /></span>
  {:else if marker === "work"}
    <span class="glyph ring" style:--marker-progress={progress ?? UNKNOWN} in:appear out:vanish></span>
  {:else if marker === "attention" || marker === "error"}
    <span class="glyph dot" class:error={marker === "error"} in:appear out:vanish></span>
  {/if}
</span>

<style>
  /* The same 20px box as a nav item's icon, so source names line up with page labels. The
     glyphs share one cell, so a leaving one fades where the next comes in. */
  .marker {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
  }
  .glyph {
    grid-area: 1 / 1;
    display: block;
  }
  /* The icon takes the row's colour, like a page's icon, and the accent while the source plays
     (as a playing playlist row's label does). */
  .icon {
    display: grid;
    place-items: center;
  }
  /* Not `.lit`: that is app.css's global lit-edge panel (a border and an edge gradient). */
  .icon.playing {
    color: var(--accent);
  }
  .glide .icon {
    transition: color var(--dur-state) var(--ease-in-out);
  }
  /* The work ring: a conic fill masked to a ~2px stroke, the done part in the text colour over
     a faint track. The progress glides between ticks (a registered number, tokens.css). */
  .ring {
    width: 13px;
    height: 13px;
    border-radius: 50%;
    background: conic-gradient(
      var(--text) calc(var(--marker-progress) * 1turn),
      color-mix(in srgb, var(--text-muted) 32%, transparent) 0
    );
    -webkit-mask: radial-gradient(circle, transparent 4.3px, #000 4.8px);
    mask: radial-gradient(circle, transparent 4.3px, #000 4.8px);
  }
  .glide .ring {
    transition: --marker-progress 400ms linear;
  }
  .small {
    width: 12px;
    height: 12px;
  }
  .small .ring {
    width: 10px;
    height: 10px;
    -webkit-mask: radial-gradient(circle, transparent 3.2px, #000 3.7px);
    mask: radial-gradient(circle, transparent 3.2px, #000 3.7px);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--warning);
  }
  .dot.error {
    background: var(--danger);
  }

  /* Contrast themes: the record already draws in Highlight; the ring takes Highlight on
     GrayText and the dots CanvasText. */
  @media (forced-colors: active) {
    .ring,
    .dot {
      forced-color-adjust: none;
    }
    .ring {
      background: conic-gradient(Highlight calc(var(--marker-progress) * 1turn), GrayText 0);
    }
    .dot,
    .dot.error {
      background: CanvasText;
    }
    .icon.playing {
      color: Highlight;
    }
  }
</style>
