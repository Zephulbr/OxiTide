<script lang="ts">
  import { untrack } from "svelte";
  import { useRemote } from "../context";
  import { clamp } from "../dock";
  import { Finger } from "../gestures";
  import { t } from "../i18n.svelte";
  import { clock } from "../nowPlaying";
  import { Glide } from "../shell";
  import { settling, timeAt, wavePath, waveY } from "../wave";

  /// Where the track is (RM2-D20): a flat line that ripples under a finger, with the time above it. The PC hears of a
  /// new place when the finger lifts. A finger that goes down instead is the player's.
  let {
    /// It is on the screen. Else nothing has to be kept up with the time.
    seen,
  }: { seen: boolean } = $props();
  const { store, api, actions } = useRemote();

  /// What a key adds, and how long after the last one the PC hears of it.
  const KEY_MS = 5000;
  const KEYS_REST_MS = 300;

  const playing = $derived(store.state?.playing ?? false);
  const trackId = $derived(store.state?.current?.trackId);
  const duration = $derived(store.state?.durationMs ?? 0);
  let now = $state(Date.now());
  /// Where a finger or the keys have it, until the PC is told.
  let wanted = $state<number | null>(null);
  let held = $state(false);
  let width = $state(0);
  const position = $derived(Math.min(wanted ?? store.positionAt(now), duration || Infinity));

  // Between the PC's own words, once a second.
  $effect(() => {
    if (!playing || !seen) return;
    now = Date.now();
    const tick = setInterval(() => (now = Date.now()), 500);
    return () => clearInterval(tick);
  });

  /* ---- Drawing ---- */

  let root = $state<HTMLElement | null>(null);
  let whole = $state<SVGPathElement | null>(null);
  let gone = $state<SVGPathElement | null>(null);
  let cut = $state<SVGRectElement | null>(null);
  let knob = $state<SVGCircleElement | null>(null);
  let finger = 0;
  let swell = 0;

  function drawLine() {
    const d = wavePath(width, finger, swell);
    whole?.setAttribute("d", d);
    gone?.setAttribute("d", d);
    drawPlace();
  }
  function drawPlace() {
    const x = duration > 0 ? clamp(position / duration) * width : 0;
    cut?.setAttribute("width", (x + 4).toFixed(1));
    knob?.setAttribute("cx", x.toFixed(1));
    knob?.setAttribute("cy", waveY(x, finger, swell, width).toFixed(1));
  }
  const rise = new Glide(0, () => {
    swell = rise.at;
    drawLine();
  });
  const fall = new Glide(1, () => {
    swell = settling(fall.at);
    drawLine();
  });
  $effect(() => {
    void [width, whole, gone, cut, knob];
    untrack(drawLine);
  });
  $effect(() => {
    void [position, duration];
    untrack(drawPlace);
  });

  /* ---- A finger ---- */

  let pressed: Finger | null = null;
  let edge = 0;

  function place(x: number) {
    finger = clamp(x - edge, 0, width);
    wanted = timeAt(finger, width, duration);
    drawLine();
  }

  function down(event: PointerEvent) {
    if (!root || !event.isPrimary || event.button !== 0 || pressed || !duration) return;
    pressed = new Finger(event.pointerId, event.clientX, event.clientY, event.timeStamp);
    edge = root.getBoundingClientRect().left;
    held = true;
    fall.stop();
    rise.set(swell);
    rise.to(1, 200);
    place(event.clientX);
  }

  function move(event: PointerEvent) {
    if (!pressed || event.pointerId !== pressed.id) return;
    if (pressed.move(event.clientX, event.clientY, event.timeStamp)) {
      if (pressed.axis === "y" && pressed.sign > 0) return drop(false);
      try {
        root?.setPointerCapture(event.pointerId);
      } catch {
        // The finger is already gone; its end still arrives.
      }
    }
    place(event.clientX);
  }

  function up(event: PointerEvent) {
    if (!pressed || event.pointerId !== pressed.id) return;
    if (event.type === "pointerup") commit();
    else drop();
  }

  /// Leaves it where the PC is. It swings out, but not under a player that is on its way down.
  function drop(swings = true) {
    if (rested) clearTimeout(rested);
    rested = null;
    wanted = null;
    if (!pressed) return;
    pressed = null;
    held = false;
    if (!swings) return rise.to(0, 120);
    rise.stop();
    fall.set(0);
    fall.to(1, 560, (u) => u);
  }

  function commit() {
    const to = wanted;
    if (to !== null) store.noteSeek(to);
    now = Date.now();
    drop();
    if (to !== null) void api.seek(to).catch((e) => actions.fail(e));
  }

  // It was a place in the track before.
  $effect(() => {
    void trackId;
    untrack(() => drop());
  });

  /* ---- Keys ---- */

  let rested: ReturnType<typeof setTimeout> | null = null;
  function key(event: KeyboardEvent) {
    if (!duration) return;
    const by = { ArrowRight: KEY_MS, ArrowUp: KEY_MS, ArrowLeft: -KEY_MS, ArrowDown: -KEY_MS }[event.key];
    const to = event.key === "Home" ? 0 : event.key === "End" ? duration : by === undefined ? null : position + by;
    if (to === null) return;
    event.preventDefault();
    wanted = clamp(to, 0, duration);
    if (rested) clearTimeout(rested);
    rested = setTimeout(commit, KEYS_REST_MS);
  }
  $effect(() => () => {
    if (rested) clearTimeout(rested);
    rise.stop();
    fall.stop();
  });
</script>

<div
  class="seek"
  class:held
  bind:this={root}
  bind:clientWidth={width}
  role="slider"
  tabindex="0"
  aria-label={t("np.seek")}
  aria-valuemin="0"
  aria-valuemax={Math.round(duration / 1000)}
  aria-valuenow={Math.round(position / 1000)}
  aria-valuetext={t("np.positionOf", { position: clock(position), duration: clock(duration) })}
  onpointerdown={down}
  onpointermove={move}
  onpointerup={up}
  onpointercancel={up}
  onkeydown={key}
>
  <svg aria-hidden="true">
    <defs><clipPath id="seek-gone"><rect x="-4" y="-20" height="80" width="0" bind:this={cut} /></clipPath></defs>
    <path class="whole" bind:this={whole} />
    <g clip-path="url(#seek-gone)"><path class="gone" bind:this={gone} /></g>
    <circle bind:this={knob} />
  </svg>
  {#if held}
    <span class="time" style:left={`${clamp(((wanted ?? 0) / (duration || 1)) * width, 24, Math.max(24, width - 24))}px`} aria-hidden="true">
      {clock(position)}
    </span>
  {/if}
  <span class="times muted" aria-hidden="true">
    <span>{clock(position)}</span>
    <span>−{clock(duration - position)}</span>
  </span>
</div>

<style>
  .seek {
    position: relative;
    height: 50px;
    margin-top: 8px;
    cursor: pointer;
    touch-action: none;
  }
  .seek::before {
    content: "";
    position: absolute;
    inset: -8px 0 0;
  }
  svg {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 36px;
    overflow: visible;
  }
  path {
    fill: none;
    stroke-width: 3.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .whole {
    stroke: color-mix(in srgb, var(--text) 20%, transparent);
  }
  .gone {
    stroke: var(--accent);
  }
  circle {
    r: 6.5px;
    fill: var(--accent);
    filter: drop-shadow(0 1px 2px rgb(var(--drop-ink) / calc(0.5 * var(--drop-depth))));
    transition: r 0.12s var(--ease-enter);
  }
  .held circle {
    r: 10px;
  }
  .times {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    display: flex;
    justify-content: space-between;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
    pointer-events: none;
  }
  .time {
    position: absolute;
    top: -38px;
    padding: 3px 9px;
    border-radius: 9px;
    background: var(--remote-glass-solid);
    box-shadow: var(--shadow-raised), 0 6px 18px rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
    font-size: 13px;
    font-weight: 700;
    font-variant-numeric: tabular-nums;
    transform: translateX(-50%);
    pointer-events: none;
    animation: up 0.12s var(--ease-enter);
  }
  @keyframes up {
    from {
      opacity: 0;
      transform: translateX(-50%) scale(0.9);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .time {
      animation: none;
    }
  }
</style>
