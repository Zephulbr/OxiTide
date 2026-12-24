<script lang="ts">
  import type { PanelGlass, ShownMaterial } from "../../../api";
  import { appearance } from "../../../appearance.svelte";
  import DeskPicture from "./DeskPicture.svelte";
  import GrainPicture from "./GrainPicture.svelte";

  /// A tile for Glass and its materials: OxiTide's window on a drawn piece of desktop, with another
  /// window partly behind it. A sample of Atmosphere's tokens (`data-sample`, tokens.css), whatever
  /// the page's mode. The tint and the bar's glass are the app's own recipes at the picture's scale.
  let {
    material,
    tintColor,
    tint,
    panels,
    grain = false,
  }: {
    material: ShownMaterial;
    /// CSS colour of the tint over the material, and its alpha in percent.
    tintColor: string;
    tint: number;
    panels: PanelGlass;
    grain?: boolean;
  } = $props();
</script>

<span
  class="scene"
  data-sample
  data-mode="atmosphere"
  data-theme={appearance.resolvedTheme}
  style:--dyn-primary="inherit"
  style:--dyn-on-primary="inherit"
  style:--dyn-tertiary="inherit"
  style:--tint-color={tintColor}
  style:--tint={`${tint}%`}
  style:--dim={`${panels.dim}%`}
  style:--blur={panels.blur}
  style:--ground={`var(--ground-${material}, var(--bg))`}
  style:--hold={material === "wallpaper" ? "brightness(1)" : `url(#glass-panel-${material})`}
>
  <DeskPicture />
  <span class="win">
    {#if material !== "mica"}<span class="behind"><DeskPicture bare={material === "wallpaper"} /></span>{/if}
    <span class="shade" class:see-through={material !== "mica"}></span>
    <span class="app">
      <span class="tint"></span>
      <span class="side"></span>
      <span class="cards">{#each { length: 4 } as _, i (i)}<span></span>{/each}</span>
      <span class="bar"><span class="title"></span><span class="play"></span></span>
    </span>
    {#if grain}<GrainPicture />{/if}
  </span>
</span>

<style>
  .scene {
    /* One pixel of a 1280 x 800 window that is 84 % of the picture. */
    --u: calc(84cqw / 1280);
    position: relative;
    display: block;
    width: 100%;
    aspect-ratio: 16 / 10;
    overflow: hidden;
    contain: layout paint;
    container-type: inline-size;
    border-radius: 6px;
    box-shadow: 0 0 0 1px var(--line);
    text-align: left;
    transition: none;
  }
  .scene span {
    display: block;
  }
  .win {
    position: absolute;
    inset: 9% 8%;
    overflow: hidden;
    border-radius: 5px;
    background: var(--bg);
    box-shadow: 0 0 0 1px rgb(255 255 255 / 0.14), 0 5px 16px rgb(0 0 0 / 0.5);
  }
  /* Acrylic: the same desktop in the same place, blurred and darkened as Windows does it. The
     wallpaper on Linux likewise, without the window that lies on it. */
  .behind {
    position: absolute;
    top: -10.98%;
    left: -9.52%;
    width: 119.05%;
    height: 121.95%;
    filter: blur(calc(var(--u) * 58));
  }
  .shade {
    position: absolute;
    inset: 0;
    /* Mica: one tone from the wallpaper. */
    background: #28262f;
  }
  .shade.see-through {
    background: rgb(36 36 39 / 0.7);
  }
  /* Windows' light materials, from the measured values (spike note, finding 19). */
  .scene[data-theme="light"] .shade {
    background: #f4f1f3;
  }
  .scene[data-theme="light"] .shade.see-through {
    background: rgb(211 211 213 / 0.64);
  }
  /* The page in a layer of its own, as the see-through page is: the glass blurs only what is in
     here, and its filter puts the material's grey under it. */
  .app {
    position: absolute;
    inset: 0;
    opacity: 0.999;
  }
  .app > span {
    position: absolute;
  }
  .tint {
    inset: 0;
    background: color-mix(in srgb, var(--tint-color) var(--tint), transparent);
  }
  .side {
    top: 0;
    bottom: 0;
    left: 0;
    width: 19%;
    border-right: 1px solid var(--line);
    background: var(--surface-chrome);
  }
  .side::before {
    content: "";
    position: absolute;
    top: 9%;
    right: 22%;
    left: 14%;
    height: 58%;
    background: repeating-linear-gradient(
      var(--text-muted) 0 calc(var(--u) * 11),
      transparent 0 calc(var(--u) * 34)
    );
    opacity: 0.62;
  }
  .cards {
    top: 7%;
    left: 22%;
    display: grid !important;
    grid-template-columns: repeat(4, 20.5%);
    gap: 3%;
    width: 82%;
  }
  .cards > span {
    aspect-ratio: 1;
    border-radius: 3px;
    background: linear-gradient(135deg, var(--accent), color-mix(in srgb, var(--quality-tier) 60%, var(--bg)));
  }
  .cards > span:nth-child(even) {
    opacity: 0.75;
  }
  .bar {
    right: 1.8%;
    bottom: 3%;
    left: 20.8%;
    height: 12%;
    border: 1px solid var(--line);
    border-radius: 4px;
    /* `--panel-shade` (glass.css), for this picture's material and tint. */
    --shade: color-mix(
      in srgb,
      #000 var(--shade-depth, 0%),
      color-mix(in srgb, var(--tint-color) var(--tint), var(--ground))
    );
    background: color-mix(in srgb, var(--shade) var(--dim), transparent);
    backdrop-filter: blur(calc(var(--u) * var(--blur))) saturate(1.6) var(--hold);
    box-shadow: 0 3px 10px rgb(0 0 0 / 0.35);
  }
  .scene[data-theme="light"] .bar {
    --shade: var(--bg);
  }
  .play {
    position: absolute;
    top: 50%;
    left: 50%;
    height: 58%;
    aspect-ratio: 1;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: var(--accent);
  }
  .title {
    position: absolute;
    top: 32%;
    left: 5%;
    width: 24%;
    height: 36%;
    background: linear-gradient(var(--text) 0 38%, transparent 0 62%, var(--text-muted) 0);
  }
</style>
