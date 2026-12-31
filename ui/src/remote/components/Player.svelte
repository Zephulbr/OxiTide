<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { useFrame, useRemote } from "../context";
  import { bottom, clamp, playerFrame, smooth } from "../dock";
  import { drags, type Drags } from "../drags";
  import { endsOpen } from "../gestures";
  import { t } from "../i18n.svelte";
  import NowPlaying from "../pages/NowPlaying.svelte";
  import Queue from "../pages/Queue.svelte";
  import Backdrop from "./Backdrop.svelte";

  /// The player (RM2-D16): it grows out of the small one over the page, with the finger or by a tap, and goes back
  /// the same way. Its insides are Now Playing and the queue as they were (plan P-4).
  let {
    /// Something may open it soon: its insides are drawn, so that the first frame of it is not late.
    near,
    onsettle,
  }: { near: boolean; onsettle: (open: boolean, quick: boolean) => void } = $props();

  const { store } = useRemote();
  const { nav, shell } = useFrame();

  const open = $derived(nav.has("player"));
  const queue = $derived(nav.has("panel"));
  // Once drawn it stays: opening it again costs nothing.
  let drawn = $state(false);
  $effect.pre(() => {
    if (near || open) drawn = true;
  });

  let root = $state<HTMLElement | null>(null);
  let ground = $state<HTMLElement | null>(null);
  let inside = $state<HTMLElement | null>(null);
  let close = $state<HTMLButtonElement | null>(null);

  $effect(() => {
    if (!root || !ground || !inside) return;
    const at = { root, ground, inside };
    return shell.watch(() => {
      const { width, height, base } = shell.room;
      const p = shell.player.at;
      at.root.style.visibility = p > 0 && width ? "visible" : "hidden";
      if (p <= 0 || !width) return;
      const from = bottom(width, { away: shell.away.at }).glass;
      const f = playerFrame({ ...from, y: base + from.y }, width, height, p);
      const inset = [f.top, f.right, f.bottom, f.left].map((side) => `${side.toFixed(1)}px`).join(" ");
      at.root.style.clipPath = p >= 1 ? "none" : `inset(${inset} round ${f.radius.toFixed(1)}px)`;
      at.ground.style.opacity = smooth(0.02, 0.26, p).toFixed(3);
      at.inside.style.opacity = smooth(0.12, 0.6, p).toFixed(3);
      at.inside.style.transform = p >= 1 ? "" : `translateY(${((1 - p) * 36).toFixed(1)}px)`;
    });
  });

  // It takes the focus with it, and leaves it where it came from.
  let came: Element | null = null;
  $effect(() => {
    if (open) {
      came = document.activeElement;
      close?.focus({ preventScroll: true });
    } else if (came instanceof HTMLElement) {
      came.focus({ preventScroll: true });
      came = null;
    }
  });

  let opened = 0;
  const pull: Drags = {
    claim(finger, start) {
      if (finger.axis !== "y" || finger.sign < 0) return false;
      // From anywhere, but for the cover while it is the volume, the seek line, and what scrolls by itself.
      if (start.closest("[role='slider']:not([aria-disabled='true']), input, .lyrics, .scroller")) return false;
      shell.player.stop();
      opened = shell.player.at;
      return true;
    },
    drag(finger) {
      const { width, base } = shell.room;
      shell.player.set(clamp(opened - finger.dy / (base + bottom(width, { away: shell.away.at }).glass.y)));
    },
    end(finger, time, lifted) {
      const speed = finger.speed("y", time);
      onsettle(!lifted || endsOpen(shell.player.at, speed), Math.abs(speed) >= 0.35);
    },
  };
</script>

<section class="player" bind:this={root} aria-label={t("np.label")} inert={!open || nav.has("sheet")} use:drags={pull}>
  <div class="ground" bind:this={ground}><Backdrop cover={store.state?.current?.cover ?? null} hidden={!open && !near} /></div>
  <div class="inside" bind:this={inside}>
    <header>
      <button class="icon-btn" bind:this={close} aria-label={t("player.close")} onclick={() => nav.close("player")}>
        <Icon name="chevron-down" size={24} />
      </button>
      <div class="seg well" role="group" aria-label={t("player.show")}>
        <button class:plate={!queue} aria-pressed={!queue} onclick={() => nav.close("panel")}>{t("tab.playing")}</button>
        <button class:plate={queue} aria-pressed={queue} onclick={() => nav.show("panel")}>{t("tab.queue")}</button>
      </div>
    </header>
    <div class="face">
      {#if drawn}
        {#if queue}<Queue />{:else}<NowPlaying shown={open} />{/if}
      {/if}
    </div>
  </div>
</section>

<style>
  .player {
    position: fixed;
    inset: 0;
    z-index: 30;
    overflow: hidden;
    visibility: hidden;
    touch-action: none;
    will-change: clip-path;
  }
  .ground {
    position: absolute;
    inset: 0;
  }
  .inside {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    padding-top: env(safe-area-inset-top);
  }
  header {
    position: relative;
    flex: none;
    display: flex;
    justify-content: center;
    align-items: center;
    height: 52px;
    margin-top: 4px;
  }
  header .icon-btn {
    position: absolute;
    left: 8px;
    color: var(--text);
  }
  .face {
    flex: 1;
    min-height: 0;
  }
</style>
