<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import type { QueueItem, RemoteTrack } from "../../lib/api";
  import { useFrame, useRemote } from "../context";
  import { art } from "../convert";
  import { bottom, clamp, COVER, edgePath, glowFor, playerFrame, ringPath, smooth, tug } from "../dock";
  import { drags, type Drags } from "../drags";
  import { coverCeilings } from "../dynamic.svelte";
  import { bottomReturns, endsOpen, meaning, swiped, SWIPES, type Move } from "../gestures";
  import { t } from "../i18n.svelte";
  import { motion } from "../motion";
  import { GLIDE, Glide } from "../shell";
  import { Spin } from "../spin";
  import { Turns } from "../turns.svelte";

  /// What plays, at the bottom of every page (RM2-D10 to D14): the cover, and a bar of glass that comes out of it.
  /// Scrolled away, the cover crosses to the right and is all that stays: a small record with the progress round it.
  /// Swiped, it skips; pulled up it becomes the player, and pulled down the rest comes back.
  let {
    track,
    /// A finger goes for the player: it may be about to open.
    onnear,
    /// The finger let go: open the player, or put it away.
    onsettle,
  }: { track: RemoteTrack; onnear: () => void; onsettle: (open: boolean, quick: boolean) => void } = $props();

  const { store, api, actions } = useRemote();
  const { nav, shell } = useFrame();

  /// A sleeve instead of a record comes with the PC's own cover shape (RM2-D17).
  const square = 0;

  const playing = $derived(store.state?.playing ?? false);
  const casting = $derived(store.state?.castDevice ?? null);
  const pictures = new Turns(() => art(track.cover, 320));
  const glow = $derived(glowFor(track.cover ? coverCeilings.get(track.cover) : undefined));

  let glass = $state<HTMLElement | null>(null);
  let bar = $state<HTMLElement | null>(null);
  let words = $state<HTMLElement | null>(null);
  let cover = $state<HTMLElement | null>(null);
  let face = $state<HTMLElement | null>(null);
  let record = $state<HTMLElement | null>(null);
  let edge = $state<SVGPathElement | null>(null);
  let ring = $state<SVGSVGElement | null>(null);
  let round = $state<SVGPathElement | null>(null);
  let hint = $state<HTMLElement | null>(null);

  /* ---- Drawing ---- */

  /// How far a finger has rolled the record.
  let roll = 0;
  let nudge = 0;
  let paint: (() => void) | null = null;
  const redraw = () => paint?.();
  /// The glass comes out of the cover the first time it is seen.
  const out = new Glide(0, redraw);
  const pulled = new Glide(0, () => {
    ({ nudge, roll } = tug(pulled.at));
    redraw();
  });
  /// The sign on the cover that says what a pull is about to do.
  const said = new Glide(0, () => {
    if (hint) hint.style.opacity = said.at.toFixed(3);
  });

  $effect(() => {
    if (!glass || !bar || !words || !cover || !face || !record || !edge || !ring || !hint) return;
    const at = { glass, bar, words, cover, face, record, edge, ring, hint };
    const turning = new Spin(record);
    paint = () => {
      const { width, height, base } = shell.room;
      if (!width) return;
      const open = shell.player.at;
      const b = bottom(width, { away: shell.away.at, out: out.at, square, nudge });
      // The player grows out of this box, so the box goes along with it for the first of the way.
      const from = { ...b.glass, y: base + b.glass.y };
      const frame = playerFrame(from, width, height, open);
      const lift = frame.top - from.y;

      at.glass.style.visibility = open < 0.3 ? "visible" : "hidden";
      at.glass.style.transform = `translate(${frame.left.toFixed(1)}px,${(frame.top - base).toFixed(1)}px)`;
      at.glass.style.width = `${(width - frame.left - frame.right).toFixed(1)}px`;
      at.glass.style.height = `${(height - frame.top - frame.bottom).toFixed(1)}px`;
      at.glass.style.borderRadius = `${frame.radius.toFixed(1)}px`;

      const gone = smooth(0.24, 0.6, shell.away.at);
      const hid = (1 - out.at) * (b.text.width - b.cover.size + 1);
      at.bar.style.transform = `translate(${(b.text.x - hid).toFixed(1)}px,${(b.text.y + lift).toFixed(1)}px)`;
      // What has not come out yet is behind the cover, not to the left of it.
      at.bar.style.clipPath = out.at < 1 ? `inset(-20px -20px -20px ${hid.toFixed(1)}px)` : "";
      at.bar.style.width = `${b.text.width.toFixed(1)}px`;
      at.bar.style.height = `${b.text.height.toFixed(1)}px`;
      at.bar.style.paddingLeft = `${b.text.indent.toFixed(1)}px`;
      at.bar.style.opacity = ((1 - smooth(0, 0.18, open)) * (1 - gone)).toFixed(3);
      at.bar.style.pointerEvents = open > 0.02 || gone > 0.5 ? "none" : "";
      at.bar.style.setProperty("--scale", b.scale.toFixed(4));
      at.bar.style.setProperty("--crossed", `${b.crossed.toFixed(1)}px`);
      at.words.style.opacity = (1 - smooth(0.04, 0.3, shell.away.at)).toFixed(3);
      at.edge.setAttribute("d", edgePath(b));

      const still = 1 - smooth(0, 0.3, open);
      at.cover.style.transform =
        `translate(${b.cover.x.toFixed(2)}px,${(b.cover.y + lift).toFixed(2)}px) scale(${b.scale.toFixed(4)})`;
      at.cover.style.opacity = still.toFixed(3);
      at.cover.style.pointerEvents = open > 0.02 ? "none" : "";
      at.face.style.borderRadius = `${((b.cover.radius / b.cover.size) * 100).toFixed(1)}%`;
      at.cover.style.setProperty("--disc", (b.lone * (1 - square)).toFixed(3));
      // Between square and round it turns upright; as a record it turns by itself.
      const disc = b.lone * (1 - square);
      if (disc < 1) turning.upright(1 - disc);
      else turning.play(untrack(() => playing) && open === 0);
      at.record.style.transform = roll ? `rotate(${(roll * (1 - square)).toFixed(2)}deg)` : "";

      at.ring.style.transform =
        `translate(${b.glass.x.toFixed(1)}px,${(b.glass.y + lift).toFixed(1)}px) scale(${(b.glass.height / 66).toFixed(4)})`;
      at.ring.style.opacity = (smooth(0.6, 1, b.lone) * (1 - smooth(0, 0.1, open))).toFixed(3);
      at.hint.style.transform = `translate(${b.cover.x.toFixed(1)}px,${(b.cover.y + lift).toFixed(1)}px)`;
    };
    const stop = shell.watch(() => paint?.());
    return () => {
      stop();
      turning.stop();
      paint = null;
    };
  });

  $effect(() => {
    void playing;
    paint?.();
  });

  // First sight: the cover is there, and the glass slides out of it.
  $effect(() => {
    const seen = setTimeout(() => out.to(1, 680, GLIDE), motion(380));
    return () => clearTimeout(seen);
  });

  /* ---- Progress: the glass's lit upper edge, and a ring round the cover that stays ---- */

  $effect(() => {
    void [track.trackId, store.state?.positionMs, store.state?.durationMs];
    const show = () => {
      const whole = store.state?.durationMs ?? 0;
      const part = whole > 0 ? clamp(store.positionAt() / whole) : 0;
      for (const line of [edge, round]) {
        if (!line) continue;
        line.style.strokeDasharray = `${part.toFixed(4)} 2`;
        line.style.opacity = part < 0.004 ? "0" : "1";
      }
    };
    show();
    if (!playing) return;
    const tick = setInterval(show, 500);
    return () => clearInterval(tick);
  });

  /* ---- A new track ---- */

  /// Which way the last skip went: the title comes in from there.
  let came: 1 | -1 = 1;
  let shownId = "";
  $effect(() => {
    const id = track.trackId;
    untrack(() => {
      const first = shownId === "";
      if (id === shownId) return;
      shownId = id;
      if (!first && motion(1) > 0) {
        words?.animate?.([{ opacity: 0, transform: `translateX(${-came * 26}px)` }, { opacity: 1, transform: "none" }], {
          duration: 300,
          easing: "cubic-bezier(0.2, 0.7, 0.3, 1)",
        });
      }
      came = 1;
    });
  });

  /// A name too long for the glass fades out at its end, then slides past once.
  function fit(line: HTMLElement) {
    const text = line.firstElementChild as HTMLElement | null;
    line.classList.remove("long");
    const more = text ? text.offsetWidth - line.clientWidth : 0;
    if (!text || more <= 1) return;
    text.style.setProperty("--run", `${-more - 18}px`);
    text.style.setProperty("--run-time", `${(4 + more / 14).toFixed(1)}s`);
    void line.offsetWidth;
    line.classList.add("long");
  }
  $effect(() => {
    void [track.title, track.artist, casting];
    const node = words;
    if (!node) return;
    const all = () => node.querySelectorAll<HTMLElement>(".line").forEach(fit);
    all();
    let width = node.clientWidth;
    const sized = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(() => {
      // While it makes room its width changes all the time, and it is fading out anyway.
      if (shell.away.at > 0 || node.clientWidth === width) return;
      width = node.clientWidth;
      all();
    });
    sized?.observe(node);
    return () => sized?.disconnect();
  });

  /* ---- Fingers ---- */

  // The rows on either side, so that a swipe can show at once what it goes to.
  $effect(() => {
    void store.queueVersion;
    for (const way of [1, -1] as const) {
      const index = store.beside(way);
      if (index === null) continue;
      const row = store.queueItem(index);
      if (!row) void store.ensureQueue(index, index + 1);
      else if (row.cover) new Image().src = art(row.cover, 320);
    }
  });

  /// Goes on or back, shown at once. Returns the row it goes to when it is known, or whether there is one.
  function skip(way: 1 | -1): QueueItem | boolean {
    const index = store.beside(way);
    if (index === null) return false;
    came = way;
    const next = store.queueItem(index);
    store.expect(index);
    // Back always goes to the track before, because it shows it coming; ⏮ keeps the PC's rule (RM2-D14).
    (way > 0 ? api.next() : api.queueJump(index)).catch((e) => {
      store.expect(null);
      actions.fail(e);
    });
    return next ?? true;
  }

  /// At the end of the queue the PC decides what the key does.
  const next = () => {
    if (!skip(1)) api.next().catch((e) => actions.fail(e));
  };

  let sign = $state<"skip-forward-solid" | "skip-back-solid">("skip-forward-solid");
  let mode: Move | null = null;
  let lone = false;
  let opened = 0;

  const swipes: Drags = {
    claim(finger) {
      mode = finger.axis && meaning("small", finger.axis, finger.sign, { lone: shell.lone, onTab: false });
      lone = shell.lone;
      if (mode === "player") {
        onnear();
        shell.player.stop();
        opened = shell.player.at;
      }
      return mode !== null;
    },
    drag(finger) {
      if (mode === "player") {
        const { base, width } = shell.room;
        const way = base + bottom(width, { away: shell.away.at }).glass.y;
        shell.player.set(clamp(opened - finger.dy / way));
      } else if (mode === "bottom") {
        shell.pull(finger.dy);
      } else if (mode === "skip" && lone) {
        pulled.set(finger.dx);
        sign = finger.dx > 0 ? "skip-forward-solid" : "skip-back-solid";
        said.set(clamp((Math.abs(finger.dx) - 3) / 14));
        hint?.classList.toggle("sure", swiped(SWIPES.lone, finger.dx, 0) !== 0);
      } else if (mode === "skip" && words) {
        words.style.transform = `translateX(${(finger.dx * 0.6).toFixed(1)}px)`;
      }
    },
    end(finger, time, lifted) {
      if (mode === "player") {
        const speed = finger.speed("y", time);
        onsettle(lifted && endsOpen(shell.player.at, speed), Math.abs(speed) >= 0.35);
      } else if (mode === "bottom") {
        shell.hide(lifted && bottomReturns(finger.dy, finger.speed("y", time)) ? 0 : 1);
      } else if (mode === "skip") {
        const way = lifted ? swiped(lone ? SWIPES.lone : SWIPES.small, finger.dx, finger.speed("x", time)) : 0;
        if (words) words.style.transform = "";
        const to = way ? skip(way) : false;
        if (lone) {
          pulled.to(0, 300);
          // Through: the sign stays for a moment.
          said.to(0, to ? 520 : 200, to ? (u) => clamp(u * 2 - 1) : (u) => u);
          if (typeof to === "object") actions.notify(t("mini.track", { title: to.title, artist: to.artist }));
        } else if (!to && motion(1) > 0) {
          words?.animate?.([{ transform: `translateX(${(finger.dx * 0.6).toFixed(1)}px)` }, { transform: "none" }], {
            duration: 200,
            easing: "ease-out",
          });
        }
      }
      mode = null;
    },
  };

  const open = () => {
    onnear();
    nav.show("player");
  };
</script>

<div class="small" use:drags={swipes}>
  <div class="glass box" bind:this={glass}></div>

  <div class="bar" bind:this={bar} style:--glow={glow}>
    {#each [0, 1] as i (i)}
      <!-- The cover carries on into the glass, mirrored at its edge, and fades out before it ends. -->
      <div class="pour" class:active={pictures.active === i} aria-hidden="true">
        {#if pictures.layers[i]}
          <i><img src={pictures.layers[i]} alt="" draggable="false" /><img src={pictures.layers[i]} alt="" draggable="false" /></i>
        {/if}
      </div>
    {/each}
    <svg class="edge" aria-hidden="true"><path bind:this={edge} pathLength="1" /></svg>
    <button class="words" bind:this={words} aria-label={t("mini.open")} onclick={open}>
      <b class="line"><span>{track.title}</span></b>
      {#if casting}
        <small class="line casting"><span><Icon name="cast" size={12} /> {t("cast.playingOn", { device: casting })}</span></small>
      {:else}
        <small class="line"><span>{track.artist}</span></small>
      {/if}
    </button>
    <button
      class="key primary round play"
      aria-label={playing ? t("np.pause") : t("np.play")}
      onclick={() => api.playPause().catch((e) => actions.fail(e))}
    >
      <Icon name={playing ? "pause" : "play"} size={20} />
    </button>
    <button class="key round" aria-label={t("np.next")} onclick={next}>
      <Icon name="skip-forward-solid" size={20} />
    </button>
  </div>

  <!-- The same as the title beside it, which a keyboard and a screen reader get. -->
  <button class="cover" bind:this={cover} tabindex="-1" aria-hidden="true" onclick={open}>
    <span class="face" bind:this={face}>
      <span class="record" bind:this={record}>
        {#each [0, 1] as i (i)}
          {#if pictures.layers[i]}
            <img class:active={pictures.active === i} src={pictures.layers[i]} alt="" draggable="false" />
          {/if}
        {/each}
        {#if !pictures.layers[pictures.active]}<Icon name="music" size={28} />{/if}
        <span class="grooves"></span>
      </span>
      <span class="shine"></span>
      <span class="hub"></span>
      <span class="gleam"></span>
    </span>
  </button>

  <svg class="ring" bind:this={ring} viewBox="0 0 66 66" aria-hidden="true">
    <path class="track" d={ringPath(square > 0)} />
    <path class="done" bind:this={round} d={ringPath(square > 0)} pathLength="1" />
  </svg>
  <div class="hint" bind:this={hint} aria-hidden="true"><Icon name={sign} size={24} /></div>
</div>

<style>
  .small {
    position: absolute;
    left: 0;
    bottom: 0;
    width: 0;
    height: 0;
    touch-action: none;
  }
  .small > * {
    position: absolute;
    left: 0;
    top: 0;
  }
  .box {
    --spot: calc(100% - 28px);
    pointer-events: none;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding-right: 15px;
    pointer-events: auto;
    touch-action: none;
  }
  .pour {
    --fade: linear-gradient(90deg, #000 calc(126px * var(--scale, 1)), transparent calc(266px * var(--scale, 1)));
    position: absolute;
    inset: 0;
    overflow: hidden;
    /* The cover's own corners, or it shows behind them. */
    border-radius: calc(14px * var(--scale, 1));
    pointer-events: none;
    opacity: 0;
    translate: var(--crossed, 0);
    -webkit-mask: var(--fade);
    mask: var(--fade);
    transition: opacity 0.7s linear;
  }
  .pour.active {
    opacity: var(--remote-pour);
  }
  .pour i {
    position: absolute;
    left: 0;
    top: 0;
    width: 76px;
    height: 76px;
    transform: scale(var(--scale, 1));
    transform-origin: 0 0;
    filter: blur(8px) saturate(1.35) brightness(var(--glow));
  }
  .pour img {
    position: absolute;
    left: -1px;
    top: -8px;
    width: 76px;
    height: 92px;
    transform-origin: 0 0;
  }
  .pour img + img {
    left: 75px;
    transform: translateX(205.2px) scaleX(-2.7);
  }
  .edge {
    position: absolute;
    left: 0;
    top: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
    fill: none;
    pointer-events: none;
  }
  .edge path {
    stroke: var(--accent);
    stroke-width: 2.5;
    stroke-linecap: round;
    filter: drop-shadow(0 1px 3px color-mix(in srgb, var(--accent) 60%, transparent));
  }
  .words {
    position: relative;
    flex: 1;
    min-width: 0;
    height: 100%;
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 1px;
    overflow: hidden;
    text-align: left;
  }
  .words b {
    font-size: 15.5px;
    font-weight: 650;
    line-height: 1.3;
  }
  .words small {
    font-size: 13px;
    line-height: 1.3;
    color: color-mix(in srgb, var(--text) 88%, transparent);
  }
  .words .casting {
    color: var(--accent);
  }
  .casting :global(svg) {
    vertical-align: -1px;
  }
  .line {
    display: block;
    overflow: hidden;
    white-space: nowrap;
  }
  .line span {
    display: inline-block;
  }
  .line:global(.long) {
    -webkit-mask: linear-gradient(90deg, #000 calc(100% - 18px), transparent);
    mask: linear-gradient(90deg, #000 calc(100% - 18px), transparent);
  }
  .line:global(.long) span {
    padding-right: 18px;
    animation: run var(--run-time) 1.4s ease-in-out;
  }
  @keyframes run {
    0%,
    100% {
      transform: none;
    }
    38%,
    62% {
      transform: translateX(var(--run));
    }
  }
  .bar .key {
    position: relative;
  }
  .bar .key::after {
    content: "";
    position: absolute;
    inset: -14px -5px;
  }
  .bar .play :global(svg *) {
    fill: currentColor;
  }
  /* The cover stands in front: its shadow falls on the glass, its edge catches the light. */
  .cover {
    width: 76px;
    height: 76px;
    transform-origin: 0 0;
    pointer-events: auto;
    touch-action: none;
    will-change: transform;
  }
  /* A finger's worth round the cover that stays. */
  .cover::before {
    content: "";
    position: absolute;
    inset: -8px;
    border-radius: 50%;
  }
  .face {
    position: absolute;
    inset: 0;
    overflow: hidden;
    border-radius: 18.4%;
    background: var(--surface-float);
    box-shadow:
      0 0 0 0.5px rgb(0 0 0 / 0.45),
      1px 0 2px rgb(0 0 0 / 0.4),
      5px 0 12px rgb(0 0 0 / 0.46);
  }
  .record,
  .grooves,
  .shine,
  .gleam {
    position: absolute;
    inset: 0;
    border-radius: inherit;
  }
  .record {
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }
  .record img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
    opacity: 0;
    transition: opacity 0.42s linear;
  }
  .record img.active {
    opacity: 1;
  }
  .grooves {
    opacity: calc(var(--disc, 0) * 0.8);
    background: repeating-radial-gradient(circle, rgb(0 0 0 / 0.22) 0 1px, transparent 1px 4px);
  }
  .shine {
    opacity: var(--disc, 0);
    background: conic-gradient(
      from 200deg,
      transparent 0deg,
      var(--vinyl-sheen) 40deg,
      transparent 100deg 180deg,
      var(--vinyl-sheen) 220deg,
      transparent 280deg
    );
  }
  .hub {
    position: absolute;
    inset: 38%;
    border-radius: 50%;
    opacity: var(--disc, 0);
    background: var(--vinyl);
    box-shadow:
      0 0 0 3px var(--quality-tier),
      inset 0 2px 6px rgb(0 0 0 / 0.55);
  }
  .gleam {
    background: linear-gradient(135deg, rgba(255, 240, 225, 0.2), transparent 38%);
    box-shadow:
      inset 0 1px 0 rgba(255, 240, 225, 0.46),
      inset 0 0 0 1px rgba(255, 240, 225, 0.14),
      inset 0 -1px 0 rgb(0 0 0 / 0.35);
  }
  .ring {
    width: 66px;
    height: 66px;
    overflow: visible;
    fill: none;
    stroke-width: 2.5;
    stroke-linecap: round;
    opacity: 0;
    pointer-events: none;
    transform-origin: 0 0;
  }
  .ring .track {
    stroke: color-mix(in srgb, var(--text) 16%, transparent);
  }
  .ring .done {
    stroke: var(--accent);
  }
  .hint {
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 50%;
    opacity: 0;
    pointer-events: none;
    color: #fff;
    background: rgb(23 18 14 / 0.62);
  }
  .hint :global(svg) {
    scale: 0.8;
    transition: scale 0.14s var(--ease-enter);
  }
  .hint:global(.sure) :global(svg) {
    scale: 1.08;
  }
  @media (max-width: 339px) {
    .bar {
      gap: 7px;
      padding-right: 10px;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .line:global(.long) span {
      animation: none;
    }
    .pour,
    .record img {
      transition-duration: 0.01s;
    }
  }
</style>
