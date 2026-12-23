<script module lang="ts">
  import type { SleeveArt } from "./features";

  /// The sleeves, and the covers in the sketches.
  export type WelcomeArtId = SleeveArt | "peaks" | "stripes" | "overlap" | "ripple" | "sun" | "moon" | "dots" | "steps";

  /// "Two sources, dovetailed along one wave": orange bars from the top, teal ones from the bottom.
  const BARS = Array.from({ length: 12 }, (_, i) => {
    const wave = 150 + 62 * Math.sin((i / 11) * Math.PI * 2 + 0.4);
    return i % 2 === 1
      ? { x: 9 + i * 24, y: wave - 22, h: 322 - wave, fill: "#2c7f82" }
      : { x: 9 + i * 24, y: -2, h: wave + 24, fill: "#dc7f38" };
  });
  /// A row of the waves on the Mixes sleeve, filled down to the bottom.
  const wave = (y: number, length: number, swing: number, shift: number) => {
    const points = Array.from({ length: 61 }, (_, i) => `${i * 5} ${Math.round((y - swing * Math.sin(((i * 5 + shift) / length) * Math.PI * 2)) * 10) / 10}`);
    return `M${points.join("L")}V300H0Z`;
  };
  const rings = (from: number, to: number, step: number) =>
    Array.from({ length: Math.floor((to - from) / step) + 1 }, (_, i) => from + i * step);
</script>

<script lang="ts">
  /// Pictures, not interface: like album covers they keep their own colours in every look.
  let { id }: { id: WelcomeArtId } = $props();
</script>

<svg class="welcome-art" viewBox="0 0 300 300" preserveAspectRatio="xMidYMid slice" aria-hidden="true" focusable="false">
  {#if id === "music"}
    <!-- A platter and its arm: a hard drive and a turntable at once. -->
    <rect width="300" height="300" fill="#d98b3f" />
    <circle cx="118" cy="186" r="152" fill="#1b1410" />
    <g fill="none" stroke="#4a3726" stroke-width="1.5">{#each rings(58, 146, 11) as r (r)}<circle cx="118" cy="186" {r} />{/each}</g>
    <circle cx="118" cy="186" r="42" fill="#f4e3c6" /><circle cx="118" cy="186" r="9" fill="#1b1410" />
    <path d="M262 28 L282 58 L176 158 L166 146 Z" fill="#f4e3c6" />
    <circle cx="262" cy="46" r="27" fill="#a84f2a" /><circle cx="262" cy="46" r="9" fill="#f4e3c6" />
  {:else if id === "sidebar"}
    <!-- Rows, one of them on its way to a new place. -->
    <rect width="300" height="300" fill="#3b2442" />
    <g fill="#b98bb4">{#each [32, 80, 176, 224] as y (y)}<rect x="34" {y} width="176" height="36" rx="4" />{/each}</g>
    <rect x="34" y="128" width="176" height="36" rx="4" fill="#2a1830" />
    <rect x="92" y="122" width="176" height="42" rx="4" fill="#ff9a76" transform="rotate(-8 180 143)" />
  {:else if id === "connect"}
    <!-- Sound leaving a corner. -->
    <rect width="300" height="300" fill="#0e3440" />
    <g fill="none" stroke-width="25">
      <path d="M44 170 A 86 86 0 0 1 130 256" stroke="#f0ead8" />
      <path d="M44 122 A 134 134 0 0 1 178 256" stroke="#7fdcec" />
      <path d="M44 74 A 182 182 0 0 1 226 256" stroke="#3a9db0" />
      <path d="M44 26 A 230 230 0 0 1 274 256" stroke="#1d6070" />
    </g>
    <circle cx="62" cy="238" r="23" fill="#ff8f5e" />
  {:else if id === "playlists"}
    <rect width="300" height="300" fill="#efe3c9" />
    {#each BARS as bar (bar.x)}<rect x={bar.x} y={bar.y} width="19" height={bar.h} fill={bar.fill} />{/each}
  {:else if id === "mixes"}
    <!-- A mix tape, its label a landscape of waves. -->
    <rect width="300" height="300" fill="#1d5343" />
    <g transform="rotate(-9 150 150)">
      <rect x="22" y="62" width="256" height="172" rx="16" fill="#f1e6cc" />
      <clipPath id="tape-label"><rect x="42" y="82" width="216" height="104" rx="8" /></clipPath>
      <g clip-path="url(#tape-label)">
        <rect x="42" y="82" width="216" height="104" fill="#bfe0b4" />
        <path d={wave(116, 92, 13, 10)} fill="#6fbf8f" /><path d={wave(140, 92, 13, 52)} fill="#2f8a6b" />
        <path d={wave(164, 92, 11, 88)} fill="#14402f" />
      </g>
      <rect x="84" y="116" width="132" height="44" rx="22" fill="#17120e" />
      <g fill="#ff8f5e"><circle cx="106" cy="138" r="14" /><circle cx="194" cy="138" r="14" /></g>
      <g fill="#17120e"><circle cx="106" cy="138" r="5.5" /><circle cx="194" cy="138" r="5.5" /></g>
      <path d="M82 234 L96 202 H204 L218 234 Z" fill="#cdbd9a" />
      <g fill="#1d5343"><circle cx="112" cy="219" r="5" /><circle cx="188" cy="219" r="5" /></g>
    </g>
  {:else if id === "sun"}
    <rect width="300" height="300" fill="#e9b949" /><circle cx="150" cy="210" r="96" fill="#c9513a" />
    <rect y="210" width="300" height="90" fill="#5e2136" />
  {:else if id === "moon"}
    <rect width="300" height="300" fill="#232a4d" /><circle cx="170" cy="130" r="82" fill="#e6e0d0" />
    <circle cx="206" cy="108" r="74" fill="#232a4d" />
  {:else if id === "dots"}
    <rect width="300" height="300" fill="#eadfca" />
    <g fill="#2f7a6b">{#each [60, 150, 240] as x (x)}{#each [60, 150, 240] as y (y)}<circle cx={x} cy={y} r={x === y ? 34 : 20} />{/each}{/each}</g>
  {:else if id === "steps"}
    <rect width="300" height="300" fill="#7a2f4a" />
    <path d="M0 300 V230 H75 V170 H150 V110 H225 V50 H300 V300 Z" fill="#f0a08f" />
  {:else if id === "peaks"}
    <rect width="300" height="300" fill="#1f3a5c" />
    <path d="M0 210 L90 90 L170 190 L220 130 L300 230 V300 H0Z" fill="#d9e4ea" />
    <path d="M0 250 L110 170 L300 270 V300 H0Z" fill="#6d93ad" />
  {:else if id === "stripes"}
    <rect width="300" height="300" fill="#d6d0c4" />
    <rect x="60" width="60" height="300" fill="#26231f" /><rect x="150" width="26" height="300" fill="#c8402f" />
  {:else if id === "overlap"}
    <rect width="300" height="300" fill="#24463a" />
    <circle cx="110" cy="130" r="80" fill="#e3c25a" />
    <circle cx="190" cy="180" r="80" fill="#7fb08a" fill-opacity="0.85" />
  {:else if id === "ripple"}
    <rect width="300" height="300" fill="#5b1f35" />
    <g fill="none" stroke="#e98ba0" stroke-width="9">{#each rings(24, 200, 22) as r (r)}<circle cx="150" cy="150" {r} />{/each}</g>
  {:else}
    <!-- Not pressed yet: a plain paper inner sleeve. -->
    <rect width="300" height="300" fill="#3a322a" />
    <path d="M0 0H300V300" fill="none" stroke="#4a4037" stroke-width="3" />
    <circle cx="150" cy="150" r="56" fill="#17120e" /><circle cx="150" cy="150" r="50" fill="#4d4238" />
    <circle cx="150" cy="150" r="5" fill="#17120e" />
  {/if}
</svg>

<style>
  .welcome-art {
    display: block;
    width: 100%;
    height: 100%;
  }
</style>
