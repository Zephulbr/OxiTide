<script lang="ts">
  /// A native range input with a filled track. `origin="center"` fills from
  /// the middle (gains that can go both ways); `vertical` stands it up for the
  /// equalizer by rotating a horizontal input, which keeps native keyboard
  /// handling and works in every webview. `oninput` fires on every step,
  /// `oncommit` once on release (for settings that persist to disk).
  let {
    value,
    min,
    max,
    step = 1,
    label,
    format,
    oninput,
    oncommit,
    origin = "min",
    vertical = false,
    readout = true,
    disabled = false,
    width = 300,
  }: {
    value: number;
    min: number;
    max: number;
    step?: number;
    label: string;
    format: (value: number) => string;
    oninput?: (value: number) => void;
    oncommit?: (value: number) => void;
    origin?: "min" | "center";
    vertical?: boolean;
    readout?: boolean;
    disabled?: boolean;
    /// Track + readout width in px (horizontal only); shrinks in narrow rows.
    width?: number;
  } = $props();

  // The thumb, fill and readout follow the pointer even when the stored value
  // only changes on release; a new stored value takes over again.
  let live = $state(0);
  $effect.pre(() => {
    live = value;
  });

  /// Where the value sits, 0 to 1.
  const at = $derived((Math.min(max, Math.max(min, live)) - min) / (max - min));
  /// The plate (app.css `.plate-range`): from the start, or from the middle, to the value.
  const plate = $derived(origin === "center" ? { lo: Math.min(at, 0.5), hi: Math.max(at, 0.5) } : { lo: 0, hi: at });
</script>

<div class="slider" class:vertical style:width={vertical ? undefined : `min(${width}px, 100%)`}>
  <div class="plate-range" class:back={origin === "center" && at < 0.5} style:--lo={plate.lo} style:--hi={plate.hi}>
    <span class="well" aria-hidden="true"></span>
    <span class="fill" aria-hidden="true"></span>
    <input
      type="range"
      {min}
      {max}
      {step}
      value={live}
      {disabled}
      aria-label={label}
      aria-valuetext={format(live)}
      oninput={(event) => {
        live = Number((event.target as HTMLInputElement).value);
        oninput?.(live);
      }}
      onchange={(event) => oncommit?.(Number((event.target as HTMLInputElement).value))}
    />
  </div>
  {#if readout}<output>{format(live)}</output>{/if}
</div>

<style>
  .slider {
    display: flex;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  /* The well, the plate and the input are app.css's `.plate-range`. Its parts are all
     positioned, so it needs a width of its own; in a row it grows with the control
     (`SettingRow`). */
  .plate-range {
    flex: 1 1 auto;
    width: 129px;
    min-width: 0;
  }
  output {
    flex: none;
    min-width: 6ch;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  /* Vertical: a fixed-height box holding the whole slider (well, plate and input) rotated
     a quarter turn, so the keyboard stays native. A fader is wider than a slider is tall
     (owner, 2026-12-21). */
  .vertical {
    position: relative;
    justify-content: center;
    width: 32px;
    height: 148px;
  }
  .vertical .plate-range {
    --thumb: 22px;
    --well: 20px;
    position: absolute;
    top: 50%;
    left: 50%;
    flex: none;
    width: 148px;
    transform: translate(-50%, -50%) rotate(-90deg);
  }
  /* The grip of the wider plate. */
  .vertical .fill::after {
    right: 8px;
    height: 10px;
    margin-top: -5px;
  }
  .vertical .back .fill::after {
    right: auto;
    left: 8px;
  }
</style>
