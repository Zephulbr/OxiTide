<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { fade } from "svelte/transition";
  import { api, WALLPAPER_EVENT, WALLPAPER_PLACE_EVENT, type Wallpaper, type WallpaperPlace } from "../api";
  import { appearance } from "../appearance.svelte";

  /// Glass on Linux (LX-D18): the desktop's wallpaper, already blurred and darkened (or
  /// lightened), under the tint and the page. On X11 it is the screen's own background, and the
  /// layer moves against the window, so the picture stands still behind it like the real one;
  /// elsewhere it covers the window.
  let wallpaper = $state.raw<Wallpaper | null>(null);
  let screen = $state<HTMLElement | null>(null);

  $effect(() => {
    let left = false;
    const stops: (() => void)[] = [];
    const follow = <T,>(event: string, take: (payload: T) => void) =>
      listen<T>(event, ({ payload }) => take(payload)).then((stop) => (left ? stop() : void stops.push(stop)));
    // The events first, so no change falls between the answer and the listening.
    Promise.all([
      follow<Wallpaper | null>(WALLPAPER_EVENT, (next) => (wallpaper = next)),
      follow<WallpaperPlace>(WALLPAPER_PLACE_EVENT, put),
    ])
      .then(() => api.getWallpaper())
      .then((now) => {
        if (!left) wallpaper = now;
      })
      .catch(() => {});
    return () => {
      left = true;
      for (const stop of stops) stop();
    };
  });

  /// Straight to the element: a drag brings one every frame.
  function put(place: WallpaperPlace | null) {
    if (!screen) return;
    screen.style.width = place ? `${place.width * 100}%` : "";
    screen.style.height = place ? `${place.height * 100}%` : "";
    screen.style.transform = place ? `translate3d(${-place.x * 100}%, ${-place.y * 100}%, 0)` : "";
  }
  $effect(() => put(wallpaper?.place ?? null));

  const src = $derived(
    wallpaper ? `oxiart://localhost/wallpaper/${wallpaper.serial}-${appearance.resolvedTheme}` : null,
  );
</script>

<div class="wallpaper" aria-hidden="true">
  <div class="screen" bind:this={screen}>
    {#key src}
      {#if src}<img {src} alt="" draggable="false" transition:fade={{ duration: appearance.reducedMotion ? 0 : 400 }} />{/if}
    {/key}
  </div>
</div>

<style>
  /* Under the tint (`#tint`, index.html), which is at -1. */
  .wallpaper {
    position: fixed;
    inset: 0;
    z-index: -2;
    overflow: hidden;
    pointer-events: none;
    background: var(--bg);
  }
  .screen {
    position: absolute;
    top: 0;
    left: 0;
    width: 100%;
    height: 100%;
    will-change: transform;
  }
  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
</style>
