<script lang="ts">
  import type { CastView } from "../cast.svelte";
  import { t, type MessageKey } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// The casting chip (spec §5.8): "Playing on <device>" with *Stop*, and the phases
  /// around it. The player bar sets it in its controls row, right of the transport, in a
  /// `cast` size container that sheds it as the room goes (below); the mini player draws
  /// it whole under the track.
  let { view, onstop }: { view: CastView; onstop: (device: string) => void } = $props();

  const LINES: Record<CastView["phase"], MessageKey> = {
    connecting: "cast.strip.connecting",
    casting: "cast.strip.casting",
    reconnecting: "cast.strip.reconnecting",
    stopping: "cast.strip.stopping",
  };

  const name = $derived(view.device.name);
  const line = $derived(t(LINES[view.phase], { device: name }));
  const stopLabel = $derived(t("cast.stopCasting", { device: name }));
</script>

<div
  class="cast-strip"
  class:waiting={view.phase !== "casting"}
  class:stoppable={view.phase !== "connecting"}
  title={line}
>
  <Icon name="cast" size={14} />
  <span class="text" role="status">{line}</span>
  {#if view.phase !== "connecting"}
    <button
      type="button"
      class="stop"
      data-floor
      disabled={view.phase === "stopping"}
      aria-label={stopLabel}
      title={stopLabel}
      onclick={() => onstop(name)}
    >
      <span class="stop-glyph" aria-hidden="true"><Icon name="square" size={9} /></span>
      <span class="stop-label">{t("cast.stop")}</span>
    </button>
  {/if}
</div>

<style>
  /* A pill of the quality plate's build (26px, 13px radius, hairline), washed in the
     accent: the cast mark, the sentence in the bar's 12px secondary type with an
     ellipsis, and *Stop* as a flat key inside its right end. */
  .cast-strip {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
    max-width: 100%;
    height: 26px;
    padding: 0 12px 0 9px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    border-radius: 13px;
    background: color-mix(in srgb, var(--accent) 10%, var(--surface-1));
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .cast-strip.stoppable {
    padding-right: 2px;
  }
  .cast-strip > :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .cast-strip.waiting > :global(svg) {
    color: var(--text-muted);
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .stop {
    display: inline-grid;
    flex: none;
    place-items: center;
    height: 20px;
    padding: 0 10px;
    border-radius: 10px;
    background: var(--surface-3);
    color: var(--text);
    font-size: 11px;
    font-weight: 700;
  }
  .stop:hover:not(:disabled) {
    background: var(--accent);
    color: var(--on-accent);
  }
  .stop-glyph {
    display: none;
  }
  .stop-glyph :global(svg) {
    fill: currentColor;
  }

  /* Shedding, in the player bar's `cast` container (the room right of the transport):
     the sentence ellipsizes first; below 168px it leaves the eye (it stays the status
     and the tooltip) and *Stop* turns to its glyph, a 20px round key; below 56px even
     that would not fit and the chip leaves the eye too: the quality plate still carries
     the cast mark and its menu *Stop casting to …*. */
  @container cast (width < 168px) {
    .cast-strip {
      gap: 6px;
      padding: 0 8px;
    }
    .cast-strip.stoppable {
      padding-right: 2px;
    }
    .text {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    .stop {
      width: 20px;
      padding: 0;
    }
    .stop-glyph {
      display: inline-grid;
    }
    .stop-label {
      display: none;
    }
  }
  @container cast (width < 56px) {
    .cast-strip {
      position: absolute;
      width: 1px;
      height: 1px;
      padding: 0;
      border: 0;
      overflow: hidden;
      clip-path: inset(50%);
    }
    .stop {
      display: none;
    }
  }
  @media (forced-colors: active) {
    .stop {
      border: 1px solid ButtonText;
    }
  }
</style>
