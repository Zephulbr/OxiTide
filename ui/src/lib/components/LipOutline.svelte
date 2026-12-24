<script lang="ts">
  /// A field and the lip that comes out under it, drawn as one well (app.css `.search-input`): the
  /// fill, the shade inside its top edge, its line and its lit lower lip, all cut from one CSS shape,
  /// so no line crosses the join and the translucent fill never doubles. Explore's search draws the
  /// same shape for a lip that is always there; here it grows from nothing (`--offer-open`, 0 to 1)
  /// and can slide out to the field's sides (`--offer-flat`, 0 to 1), the steps it leaves
  /// straightening into one panel. Every stage of both is a valid shape.
  ///
  /// It fills its positioned parent's width. The parent sets, in CSS: `--H` the field's height,
  /// `--offer-w` and `--offer-h` the open lip's size, the two stages above (app.css registers the
  /// four, so they glide), `--fill` and `--edge` the colours, `--d` the line's width.
</script>

<div class="outline" aria-hidden="true">
  <div class="lit-lip"><div></div></div>
  <div class="fill"></div>
  <div class="shade"><div><div></div></div></div>
  <div class="edge"></div>
</div>

<style>
  .outline {
    --R: var(--radius-control);
    --W: 100%;
    /* How far the lip is out, and its foot. */
    --out: calc(var(--offer-open) * var(--offer-h));
    --B: calc(var(--H) + var(--out));
    /* The concave fillets where the lip leaves the field and the lip's round foot: they grow with
       it, so they always fit in what is out. */
    --f: min(9px, var(--out) * 0.4);
    --rf: min(13px - var(--offer-flat) * (13px - var(--R)), var(--out) * 0.6);
    /* The lip's sides, as a distance from the field's; what is left of the steps as it goes flat. */
    --k: calc(1 - var(--offer-flat));
    --side: calc((50% - var(--offer-w) / 2) * var(--k));
    --eL: var(--side);
    --eR: calc(100% - var(--side));
    --rc: calc(var(--R) * var(--k));
    --fk: calc(var(--f) * var(--k));
    /* The inner line's corner centres and ends, never outside the line itself. */
    --cB: max(var(--rc), var(--d));
    --cBR: min(var(--W) - var(--rc), var(--W) - var(--d));
    --cF: max(var(--eL) - var(--fk), var(--d));
    --cFR: min(var(--eR) + var(--fk), var(--W) - var(--d));
    --fy: min(var(--H) + var(--f), var(--B) - var(--d));
    --rl: max(var(--rf), var(--d));
    --ri: max(var(--rf) - var(--d), 0.01px);
    --shape:
      hline to calc(var(--W) - var(--R)),
      arc to var(--W) var(--R) of var(--R) cw,
      vline to calc(var(--H) - var(--R)),
      arc to calc(var(--W) - var(--rc)) var(--H) of var(--rc) var(--R) cw,
      hline to calc(var(--eR) + var(--fk)),
      arc to var(--eR) calc(var(--H) + var(--f)) of var(--fk) var(--f) ccw,
      vline to calc(var(--B) - var(--rf)),
      arc to calc(var(--eR) - var(--rf)) var(--B) of var(--rf) cw,
      hline to calc(var(--eL) + var(--rf)),
      arc to var(--eL) calc(var(--B) - var(--rf)) of var(--rf) cw,
      vline to calc(var(--H) + var(--f)),
      arc to calc(var(--eL) - var(--fk)) var(--H) of var(--fk) var(--f) ccw,
      hline to var(--rc),
      arc to 0 calc(var(--H) - var(--R)) of var(--rc) var(--R) cw,
      vline to var(--R),
      arc to var(--R) 0 of var(--R) cw,
      close;
    --inset:
      move to var(--R) var(--d),
      hline to calc(var(--W) - var(--R)),
      arc to calc(var(--W) - var(--d)) var(--R) of calc(var(--R) - var(--d)) cw,
      vline to calc(var(--H) - var(--R)),
      arc to var(--cBR) calc(var(--H) - var(--d)) of calc(var(--W) - var(--d) - var(--cBR)) calc(var(--R) - var(--d)) cw,
      hline to var(--cFR),
      arc to calc(var(--eR) - var(--d)) var(--fy) of calc(var(--cFR) - var(--eR) + var(--d)) calc(var(--f) + var(--d)) ccw,
      vline to calc(var(--B) - var(--rl)),
      arc to calc(var(--eR) - var(--rl)) calc(var(--B) - var(--d)) of var(--ri) cw,
      hline to calc(var(--eL) + var(--rl)),
      arc to calc(var(--eL) + var(--d)) calc(var(--B) - var(--rl)) of var(--ri) cw,
      vline to var(--fy),
      arc to var(--cF) calc(var(--H) - var(--d)) of calc(var(--eL) + var(--d) - var(--cF)) calc(var(--f) + var(--d)) ccw,
      hline to var(--cB),
      arc to var(--d) calc(var(--H) - var(--R)) of calc(var(--cB) - var(--d)) calc(var(--R) - var(--d)) cw,
      vline to var(--R),
      arc to var(--R) var(--d) of calc(var(--R) - var(--d)) cw,
      close;
    position: absolute;
    inset: 0 0 auto;
    height: var(--B);
    pointer-events: none;
  }
  .outline div {
    position: absolute;
    inset: 0;
  }
  /* Everything but the shape, for the lit lip and the shade (see Explore's `.outline`). */
  .lit-lip,
  .shade > div > div {
    clip-path: shape(
      evenodd from -40px -40px,
      hline to calc(100% + 40px),
      vline to calc(100% + 40px),
      hline to -40px,
      close,
      move to var(--R) 0,
      var(--shape)
    );
  }
  .lit-lip > div {
    background: var(--lip);
    clip-path: shape(from var(--R) 0, var(--shape));
    transform: translateY(1px);
  }
  .fill {
    background: var(--fill);
    clip-path: shape(from var(--R) 0, var(--shape));
    transition: background var(--dur-state) var(--ease-enter);
  }
  .shade {
    clip-path: shape(from var(--R) 0, var(--shape));
  }
  .shade > div {
    filter: blur(1.5px);
  }
  .shade > div > div {
    background: var(--inset-deep);
    box-shadow: 0 0 0 40px var(--inset-deep);
    transform: translateY(1px);
  }
  .edge {
    background: var(--edge);
    clip-path: shape(evenodd from var(--R) 0, var(--shape), var(--inset));
    transition: background var(--dur-state) var(--ease-enter);
  }
  /* A contrast theme paints every background the window's colour; the line keeps its own. */
  @media (forced-colors: active) {
    .edge {
      forced-color-adjust: none;
    }
  }
</style>
