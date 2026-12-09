<script lang="ts">
  import type { LampState } from "../sourceStatus";

  /// A source's marker in the sidebar (spec 2026-12-09 sidebar sources, SB-D6): a flat dot,
  /// lit in the source's own colour while the app plays from it, filling with the work's
  /// progress while the source works, `--warning` when it needs the user, `--danger` when it
  /// failed, and unlit at rest (`sourceStatus` decides which). It is decorative: its container
  /// names the source and its state. The look lives here alone, so it can change in one place.
  let {
    tone,
    lamp,
    progress = null,
  }: {
    /// The source kind, for its colour (`data-source-tone`, app.css).
    tone: string;
    lamp: LampState;
    /// The work's progress (0 to 1); null while its size is not known.
    progress?: number | null;
  } = $props();
</script>

<span class="lamp" data-lamp={lamp} data-source-tone={tone} style:--fill={progress ?? 0.4} aria-hidden="true">
  <span class="bulb"></span>
</span>

<style>
  /* The same 20px column as a nav item's icon, so source names line up with page labels. */
  .lamp {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
  }
  /* Flat: no glow on the sidebar (Atmosphere AR-1). */
  .bulb {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: color-mix(in srgb, var(--text-muted) 34%, transparent);
  }
  [data-lamp="lit"] .bulb {
    background: var(--tone);
  }
  [data-lamp="attention"] .bulb {
    background: var(--warning);
  }
  [data-lamp="error"] .bulb {
    background: var(--danger);
  }
  /* Work: a slightly larger lamp, ringed in the source's colour and filled from the bottom to
     the progress. While the size of the work is not known yet it holds a steady part-fill. */
  [data-lamp="work"] .bulb {
    width: 10px;
    height: 10px;
    background: linear-gradient(
      to top,
      var(--tone) calc(var(--fill) * 100%),
      color-mix(in srgb, var(--text-muted) 22%, transparent) 0
    );
    box-shadow: inset 0 0 0 1.5px color-mix(in srgb, var(--tone) 60%, transparent);
  }

  /* Contrast themes: the lamp is a fill, so it takes system colours. */
  @media (forced-colors: active) {
    .bulb {
      forced-color-adjust: none;
      background: GrayText;
    }
    [data-lamp="lit"] .bulb,
    [data-lamp="attention"] .bulb,
    [data-lamp="error"] .bulb {
      background: CanvasText;
    }
    [data-lamp="work"] .bulb {
      background: linear-gradient(to top, Highlight calc(var(--fill) * 100%), Canvas 0);
      box-shadow: inset 0 0 0 1.5px Highlight;
    }
  }
</style>
