<script lang="ts">
  /// A switch built on a native checkbox: the input is invisible but fills the
  /// control, so clicks, Space and the accessibility tree all use it directly.
  /// It is the plate switch (2026-12-17, owner): a well with two slots, and a plate
  /// that moves to the slot that is set. Only the plate carries a mark: an O while
  /// off, an I while on; the marks are drawn, and hidden from assistive tech.
  let {
    checked,
    label,
    disabled = false,
    onchange,
  }: {
    checked: boolean;
    label: string;
    disabled?: boolean;
    onchange: (checked: boolean) => void;
  } = $props();
</script>

<span class="switch" class:on={checked} class:disabled>
  <input
    type="checkbox"
    {checked}
    {disabled}
    aria-label={label}
    onchange={(event) => onchange((event.target as HTMLInputElement).checked)}
  />
  <span class="track" aria-hidden="true">
    <span class="knob"></span>
    <span class="mark off">
      <svg viewBox="0 0 12 12" width="12" height="12"><circle cx="6" cy="6" r="3.4" /></svg>
    </span>
    <span class="mark on">
      <svg viewBox="0 0 12 12" width="12" height="12"><path d="M6 1v10" /></svg>
    </span>
  </span>
</span>

<style>
  .switch {
    position: relative;
    display: inline-block;
    flex: none;
    width: 50px;
    height: 26px;
  }
  input {
    position: absolute;
    inset: 0;
    z-index: 1;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  /* The well: what the plate slides along. */
  .track {
    position: absolute;
    inset: 0;
    border: 1px solid transparent;
    border-radius: 9px;
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  /* The plate: a raised key in the off slot, the accent in the on slot. It slides with
     the choice control's motion, and sits 1px higher than centred as every plate in a
     well does (DESIGN §2.18). */
  .knob {
    position: absolute;
    top: 1px;
    left: 2px;
    width: 22px;
    height: 20px;
    border-radius: 6px;
    background: var(--surface-raised);
    box-shadow: var(--shadow-raised);
    transition:
      transform var(--dur-view) var(--ease-in-out),
      background-color var(--dur-state) var(--ease-in-out);
  }
  .on .knob {
    transform: translateX(22px);
    background: var(--accent);
  }
  input:hover:not(:disabled) + .track .knob {
    background: linear-gradient(var(--surface-2), var(--surface-2)), var(--surface-raised);
  }
  .on input:hover:not(:disabled) + .track .knob {
    background: color-mix(in srgb, var(--accent) 90%, var(--text));
  }
  /* The marks sit in the slots, over the plate when it is there: the outgoing one fades
     quickly, the incoming one as the plate arrives. */
  .mark {
    position: absolute;
    top: 1px;
    display: grid;
    place-items: center;
    width: 22px;
    height: 20px;
    opacity: 0;
    pointer-events: none;
    transition: opacity 110ms var(--ease-in-out);
  }
  .mark.off {
    left: 2px;
    color: var(--text);
  }
  .mark.on {
    left: 24px;
    color: var(--on-accent);
  }
  .mark svg {
    fill: none;
    stroke: currentColor;
    stroke-linecap: round;
  }
  .mark.off svg {
    stroke-width: 1.6;
  }
  .mark.on svg {
    stroke-width: 1.8;
  }
  .switch:not(.on) .mark.off,
  .on .mark.on {
    opacity: 1;
    transition: opacity 140ms var(--ease-in-out) 90ms;
  }
  input:focus-visible + .track {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .disabled {
    opacity: 0.4;
  }
  .disabled input {
    cursor: default;
  }
  @media (prefers-reduced-motion: reduce) {
    .knob,
    .mark,
    .switch:not(.on) .mark.off,
    .on .mark.on {
      transition: none;
    }
  }
  /* Windows contrast themes (A-3): the switch paints itself in system colours (forcing
     would blank the plate): a framed well, the plate ButtonText off and Highlight on,
     its marks in Canvas. */
  @media (forced-colors: active) {
    .switch {
      forced-color-adjust: none;
    }
    .track {
      border-color: CanvasText;
      background: Canvas;
      box-shadow: none;
    }
    .knob,
    input:hover:not(:disabled) + .track .knob {
      background: ButtonText;
      box-shadow: none;
    }
    .on .knob,
    .on input:hover:not(:disabled) + .track .knob {
      background: Highlight;
    }
    .mark.off,
    .mark.on {
      color: Canvas;
    }
    input:focus-visible + .track {
      outline-color: Highlight;
    }
    .disabled {
      opacity: 1;
    }
    .disabled .track {
      border-color: GrayText;
    }
    .disabled .knob,
    .disabled.on .knob {
      background: GrayText;
    }
  }
</style>
