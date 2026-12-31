<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import type { RemoteTrack } from "../../lib/api";
  import { useFrame, useRemote } from "../context";
  import { art } from "../convert";
  import { bottom, clamp, edgePath, playerFrame, ringPath, smooth, tug } from "../dock";
  import { drags, type Drags } from "../drags";
  import { coverTones } from "../dynamic.svelte";
  import { bottomReturns, endsOpen, meaning, swiped, SWIPES, type Move } from "../gestures";
  import { t } from "../i18n.svelte";
  import { motion } from "../motion";
  import { coverShape } from "../shape.svelte";
  import { GLIDE, Glide } from "../shell";
  import { leaves, skip, type Way } from "../skips";
  import { theme } from "../theme.svelte";
  import { glowFor } from "../tones";
  import { Turns } from "../turns.svelte";

  /// What plays, at the bottom of every page (RM2-D10 to D14): the cover, and a bar of glass that comes out of it.
  /// Scrolled away, the cover crosses to the right and is all that stays, with the progress round it.
  /// Swiped, it skips; pulled up it becomes the player, and pulled down the rest comes back.
  /// The cover itself is drawn by the player (`Record.svelte`), which it grows into; here is where a finger finds it.
  let {
    track,
    /// A finger goes for the player: it may be about to open.
    onnear,
    /// The finger let go: open the player, or put it away.
    onsettle,
  }: { track: RemoteTrack; onnear: () => void; onsettle: (open: boolean, quick: boolean) => void } = $props();

  const remote = useRemote();
  const { store, api, actions } = remote;
  const { nav, shell } = useFrame();

  const sleeve = $derived(coverShape.of(store.state?.coverShape) === "sleeve");
  const playing = $derived(store.state?.playing ?? false);
  const casting = $derived(store.state?.castDevice ?? null);
  const pictures = new Turns(() => art(track.cover, 320));
  const glow = $derived(glowFor(track.cover ? coverTones.get(track.cover) : undefined, theme.current));

  let glass = $state<HTMLElement | null>(null);
  let bar = $state<HTMLElement | null>(null);
  let words = $state<HTMLElement | null>(null);
  let cover = $state<HTMLElement | null>(null);
  let edge = $state<SVGPathElement | null>(null);
  let ring = $state<SVGSVGElement | null>(null);
  let round = $state<SVGPathElement | null>(null);

  /* ---- Drawing ---- */

  let paint: (() => void) | null = null;
  /// The glass comes out of the cover the first time it is seen.
  const out = new Glide(0, () => paint?.());

  $effect(() => {
    if (!glass || !bar || !words || !cover || !edge || !ring) return;
    const at = { glass, bar, words, cover, edge, ring };
    let covered = false;
    paint = () => {
      const { width, height, base } = shell.room;
      if (!width) return;
      const open = shell.player.at;
      // Under the open player nothing of it is seen.
      if (open === 1 && covered) return;
      covered = open === 1;
      const { nudge } = tug(shell.pulled.at);
      const b = bottom(width, { away: shell.away.at, out: out.at, square: shell.square.at, nudge });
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

      at.cover.style.transform =
        `translate(${b.cover.x.toFixed(2)}px,${(b.cover.y + lift).toFixed(2)}px) scale(${b.scale.toFixed(4)})`;
      at.cover.style.pointerEvents = open > 0.02 ? "none" : "";

      at.ring.style.transform =
        `translate(${b.glass.x.toFixed(1)}px,${(b.glass.y + lift).toFixed(1)}px) scale(${(b.glass.height / 66).toFixed(4)})`;
      at.ring.style.opacity = (smooth(0.6, 1, b.lone) * (1 - smooth(0, 0.1, open))).toFixed(3);
    };
    const stop = shell.watch(() => paint?.());
    return () => {
      stop();
      paint = null;
    };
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

  /// The side a finger took the last title to. The next one comes from the other.
  let swept: Way | null = null;
  let shown: { id: string; index: number | null } | null = null;
  $effect(() => {
    const now = { id: track.trackId, index: store.state?.currentIndex ?? null };
    untrack(() => {
      const before = shown;
      shown = now;
      if (!before || before.id === now.id) return;
      const side = swept ?? leaves(before.index, now.index, store.state?.queueLen ?? 0);
      swept = null;
      if (motion(1) === 0) return;
      words?.animate?.([{ opacity: 0, transform: `translateX(${-side * 26}px)` }, { opacity: 1, transform: "none" }], {
        duration: 300,
        easing: "cubic-bezier(0.2, 0.7, 0.3, 1)",
      });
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

  /// At the end of the queue the PC decides what the key does.
  const next = () => {
    if (!skip(remote, 1)) api.next().catch((e) => actions.fail(e));
  };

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
        shell.signs = { back: finger.dx < 0, sure: swiped(SWIPES.lone, finger.dx, 0) !== 0 };
        shell.pulled.set(finger.dx);
        shell.sign.set(clamp((Math.abs(finger.dx) - 3) / 14));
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
        if (way) swept = way;
        const to = way ? skip(remote, way) : false;
        if (!to) swept = null;
        if (lone) {
          shell.pulled.to(0, 300);
          // Through: the sign stays for a moment.
          shell.sign.to(0, to ? 520 : 200, to ? (u) => clamp(u * 2 - 1) : (u) => u);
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

  <div class="bar" bind:this={bar} style:--light={glow.light} style:--strength={glow.strength}>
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
  <button class="cover" bind:this={cover} tabindex="-1" aria-hidden="true" onclick={open}></button>

  <svg class="ring" bind:this={ring} viewBox="0 0 66 66" aria-hidden="true">
    <path class="track" d={ringPath(sleeve)} />
    <path class="done" bind:this={round} d={ringPath(sleeve)} pathLength="1" />
  </svg>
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
    opacity: var(--strength);
  }
  .pour i {
    position: absolute;
    left: 0;
    top: 0;
    width: 76px;
    height: 76px;
    transform: scale(var(--scale, 1));
    transform-origin: 0 0;
    filter: blur(8px) saturate(var(--remote-pour-saturate)) brightness(var(--light));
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
    color: color-mix(in srgb, var(--text) 95%, transparent);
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
  .cover {
    width: 76px;
    height: 76px;
    transform-origin: 0 0;
    pointer-events: auto;
    touch-action: none;
  }
  /* A finger's worth round the cover that stays. */
  .cover::before {
    content: "";
    position: absolute;
    inset: -8px;
    border-radius: 50%;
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
    .pour {
      transition-duration: 0.01s;
    }
  }
  @media (forced-colors: active) {
    .pour {
      display: none;
    }
  }
</style>
