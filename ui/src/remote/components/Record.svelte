<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import type { RemoteTrack } from "../../lib/api";
  import { useFrame, useRemote } from "../context";
  import { art } from "../convert";
  import { bottom, clamp, COVER, coverAt, lerp, smooth, tug, type Spot } from "../dock";
  import { motion } from "../motion";
  import { coverShape } from "../shape.svelte";
  import { GLIDE, Glide, OUT } from "../shell";
  import { went, type Way } from "../skips";
  import { Spin } from "../spin";
  import { Turns } from "../turns.svelte";
  import type { Volume } from "../volume.svelte";

  /// The one cover there is (RM2-D16 to D19): at the bottom it is the small player's, and it grows into the player's
  /// big one and parks small over the queue. A record that turns, or a sleeve. It is only drawn here: the fingers
  /// go to what lies under it.
  let {
    track,
    /// The player is open, or about to be: the cover will be big.
    big,
    volume,
  }: { track: RemoteTrack; big: boolean; volume: Volume } = $props();

  const { store } = useRemote();
  const { shell } = useFrame();

  const playing = $derived(store.state?.playing ?? false);
  const sleeve = $derived(coverShape.of(store.state?.coverShape) === "sleeve");
  const size = $derived(big ? 640 : 320);

  /* ---- The picture ---- */

  /// What the cover shows. While it rolls away that is still the track before.
  // svelte-ignore state_referenced_locally
  let shown = $state<string | null>(track.cover ?? null);
  /// The next picture is there at once, not faded in: nobody sees it change.
  let cut = $state(false);
  let loaded: (() => void) | null = null;
  const pictures = new Turns(
    () => art(shown, size),
    () => loaded?.(),
  );

  // The covers on either side, so that a swipe can show at once what it goes to.
  $effect(() => {
    void store.queueVersion;
    for (const way of [1, -1] as const) {
      const index = store.beside(way);
      if (index === null) continue;
      const row = store.queueItem(index);
      if (!row) void store.ensureQueue(index, index + 1);
      else if (row.cover) new Image().src = art(row.cover, size);
    }
  });

  /* ---- A new track: in the player the cover rolls away and the next one rolls in (RM2-D19) ---- */

  /// How long it waits out of sight for the PC to name the track, and for its picture.
  const WAIT_MS = 900;
  const LOAD_MS = 500;
  /// `off`: on its way out. `out`: gone, and waiting.
  let stage: "still" | "off" | "out" | "in" = "still";
  let named = false;
  /// Which way the queue goes: on is 1.
  let heads: Way = 1;
  /// The next one comes from the side across from this one, which is where it leaves (1 is right).
  let side: Way = 1;
  let waiting: ReturnType<typeof setTimeout> | null = null;
  let redraw: () => void = () => {};
  let upright: () => void = () => {};

  const wait = (ms: number, then: () => void) => {
    if (waiting) clearTimeout(waiting);
    waiting = ms ? setTimeout(then, ms) : null;
  };
  /// Where nothing of it is seen any more.
  const far = () => (shell.panel.at > 0.5 ? 90 : shell.room.width * 0.78);

  /// Rolls it away, for a track further on or further back (`way`). That one comes as soon as it is known (`known`: it
  /// is already). A finger takes the cover along, right for on (`swiped`); else on brings the next one in from the
  /// right, and back the one before from the left.
  export function roll(way: Way, known: boolean, swiped = false) {
    named ||= known;
    if (stage === "off" || stage === "out") {
      // It went on, and back before the next one was there, or the other way round: that one comes from the other side.
      if (way !== heads) side = side > 0 ? -1 : 1;
      heads = way;
      if (stage === "out" && named) change();
      return;
    }
    heads = way;
    if (motion(1) === 0 || shell.player.at < 0.5) {
      shell.slid.set(0);
      return settle();
    }
    stage = "off";
    side = swiped ? way : way > 0 ? -1 : 1;
    shell.slid.to(side * far(), 180, (u) => u * u, () => {
      stage = "out";
      if (named) change();
      else wait(WAIT_MS, change);
    });
  }

  function change() {
    const was = art(shown, size);
    const next = track.cover ?? null;
    const enter = () => {
      if (stage !== "out") return;
      wait(0, () => {});
      loaded = null;
      stage = "in";
      named = false;
      upright();
      shell.slid.set(-side * far());
      shell.slid.to(0, 360, OUT, () => {
        stage = "still";
        cut = false;
      });
    };
    cut = true;
    shown = next;
    if (!next || art(next, size) === was) return enter();
    loaded = () => requestAnimationFrame(enter);
    wait(LOAD_MS, enter);
  }

  /// A finger takes hold of it, wherever it is: it is the track's that plays now.
  export function grab() {
    wait(0, () => {});
    loaded = null;
    if (stage !== "still") cut = true;
    settle();
  }

  /// Without the way there: the pictures fade into each other.
  function settle() {
    named = false;
    stage = "still";
    shown = track.cover ?? null;
  }

  let at: { id: string; index: number | null } | null = null;
  $effect(() => {
    const now = { id: track.trackId, index: store.state?.currentIndex ?? null };
    const cover = track.cover ?? null;
    untrack(() => {
      const before = at;
      at = now;
      if (!before || before.id === now.id) {
        if (stage === "still") shown = cover;
        return;
      }
      roll(went(before.index, store.state) || (stage === "still" ? 1 : heads), true);
    });
  });
  $effect(() => () => {
    if (waiting) clearTimeout(waiting);
  });

  /* ---- Drawing ---- */

  let fly = $state<HTMLElement | null>(null);
  let low = $state<HTMLElement | null>(null);
  let deep = $state<HTMLElement | null>(null);
  let record = $state<HTMLElement | null>(null);
  let grooves = $state<HTMLElement | null>(null);
  let shine = $state<HTMLElement | null>(null);
  let hub = $state<HTMLElement | null>(null);
  let gleam = $state<HTMLElement | null>(null);
  let sign = $state<HTMLElement | null>(null);

  /// A paused sleeve steps back a little; a paused record just stops.
  const back = new Glide(0, () => redraw());

  $effect(() => {
    if (!fly || !low || !deep || !record || !grooves || !shine || !hub || !gleam || !sign) return;
    const on = { fly, low, deep, record, grooves, shine, hub, gleam, sign };
    const turning = new Spin(record);
    /// How wide it is laid out; the rest is `scale`. Small at the bottom and over the queue, so that it is sharp there.
    let laid = 0;
    const paint = () => {
      const { width, height, base } = shell.room;
      if (!width) return;
      const open = shell.player.at;
      const up = shell.panel.at;
      on.fly.classList.toggle("moving", shell.between);
      const square = shell.square.at;
      const { nudge, roll: pull } = tug(shell.pulled.at);
      const b = bottom(width, { away: shell.away.at, square, nudge });
      const half = b.cover.size / 2;
      const small: Spot = { x: b.cover.x + half, y: base + b.cover.y + half, size: b.cover.size };
      // Not measured yet, or a page without a layout.
      const deck = shell.deck.size > 0 ? shell.deck : { x: width / 2, y: height * 0.36, size: width * 0.8 };
      const { slid } = shell;
      const corners = (b.cover.radius / b.cover.size) * 100;
      const c = coverAt(small, corners, deck, shell.parked, { open, up, square, lone: b.lone, slid: slid.at, back: back.at });

      const wide = open === 0 || up === 1 ? COVER : deck.size;
      if (wide !== laid) {
        laid = wide;
        on.fly.style.width = on.fly.style.height = `${wide.toFixed(1)}px`;
        on.fly.style.setProperty("--s", `${wide.toFixed(1)}px`);
      }
      const scale = c.size / wide;
      on.fly.style.transform =
        `translate(${(c.x - c.size / 2).toFixed(2)}px,${(c.y - c.size / 2 - base).toFixed(2)}px) scale(${scale.toFixed(4)})`;
      on.fly.style.borderRadius = `${c.corners.toFixed(1)}%`;
      on.fly.style.opacity = slid.at ? (1 - smooth(far() * 0.55, far(), Math.abs(slid.at))).toFixed(3) : "";

      const still = (1 - smooth(0, 0.3, open)).toFixed(3);
      on.low.style.opacity = still;
      on.gleam.style.opacity = still;
      const grown = smooth(0.45, 1, open);
      on.deep.style.opacity = (grown * (1 - up * 0.6)).toFixed(3);
      const label = Math.max(grown, b.lone);
      on.grooves.style.opacity = (Math.max(b.lone * 0.8 * (1 - grown), grown * (1 - up)) * (1 - square)).toFixed(3);
      on.shine.style.opacity = (label * (1 - square)).toFixed(3);
      on.hub.style.setProperty("--label", label.toFixed(3));
      on.hub.style.setProperty("--ring", `${(lerp(3 * b.scale, lerp(3, 1.6, up), open) / scale).toFixed(2)}px`);

      // Between square and round it stands up; as a record it turns by itself.
      if (c.disc < 1) turning.upright(1 - c.disc);
      else turning.play(untrack(() => playing));
      const rolled = slid.at * smooth(0.3, 0.7, open);
      const angle = (rolled / (c.size / 2)) * 57.3 * (up > 0.5 ? 0.3 : 1) + pull;
      // A sleeve does not roll: it leans.
      const lean = square && rolled ? `perspective(900px) rotateY(${(clamp((rolled / width) * 56, -30, 30) * square).toFixed(1)}deg)` : "";
      on.record.style.transform = angle && square < 1 ? `rotate(${(angle * (1 - square)).toFixed(2)}deg)` : lean;

      on.sign.style.opacity = shell.sign.at.toFixed(3);
      if (shell.sign.at > 0) {
        on.sign.style.transform = `translate(${b.cover.x.toFixed(1)}px,${b.cover.y.toFixed(1)}px)`;
        on.sign.classList.toggle("back", shell.signs.back);
        on.sign.classList.toggle("sure", shell.signs.sure);
      }
    };
    redraw = paint;
    upright = () => turning.upright(1);
    const stop = shell.watch(paint);
    return () => {
      stop();
      turning.stop();
      redraw = () => {};
    };
  });

  let dressed = false;
  $effect(() => {
    const goal = sleeve ? 1 : 0;
    untrack(() => (dressed ? shell.square.to(goal, 460, GLIDE) : shell.square.set(goal)));
    dressed = true;
  });
  $effect(() => {
    const goal = playing ? 0 : 1;
    untrack(() => {
      back.to(goal, 320);
      redraw();
    });
  });
</script>

<div class="sky" class:sleeve class:loud={volume.line} aria-hidden="true">
  <div class="fly" bind:this={fly}>
    <span class="low" bind:this={low}></span>
    <span class="deep" bind:this={deep}></span>
    <span class="record" bind:this={record}>
      {#each [0, 1] as i (i)}
        {#if pictures.layers[i]}
          <img class:active={pictures.active === i} class:cut src={pictures.layers[i]} alt="" draggable="false" />
        {/if}
      {/each}
      {#if !pictures.layers[pictures.active]}<Icon name="music" size={28} />{/if}
      <span class="grooves" bind:this={grooves}></span>
    </span>
    <span class="shine" bind:this={shine}></span>
    <span class="hub" bind:this={hub}>
      <span class="says">
        <Icon name={volume.fixed ? "lock" : volume.percent === 0 ? "volume-x" : volume.percent < 50 ? "volume-1" : "volume-2"} />
        <b>{volume.percent}</b>
      </span>
    </span>
    <span class="gleam" bind:this={gleam}></span>
  </div>
  <div class="sign" bind:this={sign}>
    <span class="on"><Icon name="skip-forward-solid" size={24} /></span>
    <span class="off"><Icon name="skip-back-solid" size={24} /></span>
  </div>
</div>

<style>
  /* On the same line at the bottom as the small player (`Dock`), and over the open player. */
  .sky {
    position: fixed;
    left: 0;
    bottom: env(safe-area-inset-bottom);
    z-index: 31;
    width: 0;
    height: 0;
    pointer-events: none;
  }
  /* `--s` is its width as it is laid out: what is drawn on it is measured in that, so it looks the same whether it
     is laid out small or big. */
  .fly {
    --s: 76px;
    position: absolute;
    left: 0;
    top: 0;
    width: var(--s);
    height: var(--s);
    transform-origin: 0 0;
    will-change: transform;
  }
  /* As in the player: what fades is a layer meanwhile. */
  .fly:global(.moving) > *,
  .fly:global(.moving) .grooves {
    will-change: opacity;
  }
  .fly > *,
  .grooves {
    position: absolute;
    inset: 0;
    border-radius: inherit;
  }
  /* Small, its shadow falls on the glass beside it. */
  .low {
    box-shadow:
      0 0 0 calc(var(--s) * 0.0066) rgb(var(--drop-ink) / calc(0.45 * var(--drop-depth))),
      calc(var(--s) * 0.013) 0 calc(var(--s) * 0.026) rgb(var(--drop-ink) / calc(0.4 * var(--drop-depth))),
      calc(var(--s) * 0.066) 0 calc(var(--s) * 0.158) rgb(var(--drop-ink) / calc(0.46 * var(--drop-depth)));
  }
  .deep {
    opacity: 0;
    box-shadow:
      0 calc(var(--s) * 0.08) calc(var(--s) * 0.154) rgb(var(--drop-ink) / calc(0.5 * var(--drop-depth))),
      0 calc(var(--s) * 0.01) calc(var(--s) * 0.025) rgb(var(--drop-ink) / calc(0.35 * var(--drop-depth)));
  }
  /* A layer of its own even when it stands still: its pictures are stacked, and the label lies over them. */
  .record {
    isolation: isolate;
    display: grid;
    place-items: center;
    overflow: hidden;
    color: var(--text-muted);
    background: var(--surface-float);
  }
  .record > :global(svg) {
    width: 37%;
    height: 37%;
  }
  /* The next picture comes in over the one before, which stays until it is covered: no dip in between. */
  .record img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    opacity: 0;
    transition: opacity 0s linear 0.42s;
  }
  .record img.active {
    z-index: 1;
    opacity: 1;
    transition: opacity 0.42s linear;
  }
  .record img.cut {
    transition: none;
  }
  .grooves {
    z-index: 2;
    opacity: 0;
    background: repeating-radial-gradient(circle, rgb(0 0 0 / 0.22) 0 1px, transparent 1px 4px);
  }
  /* Light from both sides, as the desktop's record has it. Not a conic gradient: Chromium takes a quarter of a second
     to get ready for its first one, which was the moment the player opened. */
  .shine {
    opacity: 0;
    rotate: 60deg;
    background:
      radial-gradient(36% 52% at 50% 100%, var(--vinyl-sheen), transparent),
      radial-gradient(36% 52% at 50% 0%, color-mix(in srgb, var(--vinyl-sheen) 60%, transparent), transparent);
  }
  .fly .hub {
    inset: 38%;
    display: grid;
    place-items: center;
    border-radius: 50%;
    opacity: var(--label, 0);
    background: var(--vinyl);
    box-shadow:
      0 0 0 var(--ring, 3px) var(--quality-tier),
      inset 0 calc(var(--s) * 0.006) calc(var(--s) * 0.02) rgb(0 0 0 / 0.55);
  }
  /* The sleeve has no label to say the volume on: one comes up while the line is there. */
  .sleeve .hub {
    opacity: 0;
    transition: opacity 0.2s linear;
    box-shadow:
      0 0 0 var(--ring, 3px) var(--quality-tier),
      0 calc(var(--s) * 0.025) calc(var(--s) * 0.07) rgb(0 0 0 / 0.5);
  }
  .sleeve.loud .hub {
    opacity: var(--label, 0);
  }
  .says {
    display: grid;
    justify-items: center;
    gap: 0.12em;
    /* As large as the label it stands on, whatever the phone does to texts. */
    font-size: calc(var(--s) * 0.09 / (1 + var(--large, 0)));
    line-height: 1;
    font-variant-numeric: tabular-nums;
    letter-spacing: -0.02em;
    color: #fff;
    opacity: 0;
    transform: scale(0.8);
    transition:
      opacity 0.2s,
      transform 0.2s var(--ease-enter);
  }
  .loud .says {
    opacity: 1;
    transform: none;
  }
  .says b {
    font-weight: 750;
  }
  .says :global(svg) {
    width: 0.62em;
    height: 0.62em;
    opacity: 0.7;
  }
  .gleam {
    background: linear-gradient(135deg, rgba(255, 240, 225, 0.2), transparent 38%);
    box-shadow:
      inset 0 calc(var(--s) * 0.0132) 0 rgba(255, 240, 225, 0.46),
      inset 0 0 0 calc(var(--s) * 0.0132) rgba(255, 240, 225, 0.14),
      inset 0 calc(var(--s) * -0.0132) 0 rgb(0 0 0 / 0.35);
  }
  .sign {
    position: absolute;
    left: 0;
    top: 0;
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 50%;
    opacity: 0;
    color: #fff;
    background: rgb(23 18 14 / 0.62);
  }
  .sleeve .sign {
    border-radius: 18.4%;
  }
  .sign span {
    grid-area: 1 / 1;
    display: grid;
    scale: 0.8;
    transition: scale 0.14s var(--ease-enter);
  }
  .sign:global(.sure) span {
    scale: 1.08;
  }
  .sign .off,
  .sign:global(.back) .on {
    visibility: hidden;
  }
  .sign:global(.back) .off {
    visibility: visible;
  }
  @media (prefers-reduced-motion: reduce) {
    .record img.active,
    .says {
      transition-duration: 0.01s;
    }
    .record img {
      transition-delay: 0.01s;
    }
  }
</style>
