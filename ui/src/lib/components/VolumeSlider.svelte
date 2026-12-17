<script lang="ts">
  import type { Player } from "../player.svelte";
  import { shownVolume, volumeIcon } from "../player.svelte";

  import Icon from "./Icon.svelte";
  import { t } from "../i18n.svelte";

  let {
    player,
    iconSize = 18,
    width = "146px",
  }: { player: Player; iconSize?: number; width?: string } = $props();

  /// Exclusive output plays at 100% and leaves the level to the device: the
  /// slider shows full and locks, with a lock in place of the mute button.
  const fixed = $derived(player.state.volume_fixed);
  const volume = $derived(shownVolume(player.state));
  const muted = $derived(volume === 0);
  const icon = $derived(fixed ? "lock" : volumeIcon(volume));
  const FIXED_HINT = $derived(t("volume.fixed"));</script>

<div class="volume" class:fixed style:width={width} title={fixed ? FIXED_HINT : undefined}>
  <button
    class="mute"
    class:on={muted}
    data-floor
    disabled={fixed}
    onclick={() => player.toggleMute()}
    aria-label={fixed ? FIXED_HINT : muted ? t("volume.unmute") : t("volume.mute")}
    title={fixed ? FIXED_HINT : muted ? t("volume.unmute") : t("volume.mute")}
    aria-pressed={fixed ? undefined : muted}
  ><Icon name={icon} size={iconSize} /></button>
  <!-- The plate slider (app.css `.plate-range`), as in Settings. -->
  <div class="plate-range" style:--lo="0" style:--hi={volume}>
    <span class="well" aria-hidden="true"></span>
    <span class="fill" aria-hidden="true"></span>
    <input
      type="range" min="0" max="1" step="0.01" value={volume} data-perf-volume
      disabled={fixed}
      oninput={(e) => player.setVolume(Number((e.currentTarget as HTMLInputElement).value))}
      onchange={(e) => player.setVolume(Number((e.currentTarget as HTMLInputElement).value), true)}
      aria-label={t("volume.label")}
      aria-valuetext={fixed ? "100%, fixed in exclusive mode" : `${Math.round(volume * 100)}%`}
    />
  </div>
</div>

<style>
  .volume {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .mute {
    flex: 0 0 auto;
    display: inline-grid;
    place-items: center;
    width: 30px;
    height: 30px;
    border-radius: 50%;
    color: var(--text-muted);
    transition:
      color var(--dur-micro),
      background-color var(--dur-micro),
      transform var(--dur-micro) var(--ease-enter);
  }
  .mute:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  .mute:active {
    transform: scale(0.92);
  }
  .mute.on {
    color: var(--accent);
  }
  .mute:disabled {
    cursor: default;
  }
  .mute:disabled:hover {
    background: none;
    color: var(--text-muted);
  }
  .mute:disabled:active {
    transform: none;
  }

  /* The well, the plate and the input are app.css's `.plate-range`. */
  .plate-range {
    flex: 1;
    min-width: 0;
  }
  /* On hover the volume picks up the play button's accent glow around its well, as the old
     track did (owner, 2026-12-17: the plate slider had lost it). Not while held at 100%. */
  .well {
    transition: box-shadow var(--dur-state) var(--ease-enter);
  }
  .volume:not(.fixed) .plate-range:hover .well {
    box-shadow:
      var(--shadow-sunken),
      0 1px 0 var(--lip),
      0 0 9px color-mix(in srgb, var(--accent) 80%, transparent);
  }

  /* Held at 100% (ASIO): the level reads full in a muted plate, dimmed, and takes no
     input. The slider's own disabled dimming is replaced by the whole control's. */
  .fixed {
    opacity: 0.55;
  }
  .fixed .plate-range {
    opacity: 1;
  }
  .fixed .fill {
    background: var(--text-muted);
  }
  .fixed .mute,
  .fixed .plate-range input {
    cursor: not-allowed;
  }
  .fixed .mute:hover {
    background: none;
    color: var(--text-muted);
  }
  @media (forced-colors: active) {
    .fixed .fill {
      background: GrayText;
    }
    .mute.on {
      color: Highlight;
    }
  }
</style>
