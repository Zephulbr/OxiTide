<script lang="ts">
  import type { CastView } from "../cast.svelte";
  import { t, type MessageKey } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// The casting chip (spec §5.8): "Playing on <device>" with *Stop*, and the phases
  /// around it. The player bar sets it in its controls row, right of the transport, in a
  /// `cast` size container that sheds it as the room goes (below); the mini player draws
  /// it whole under the track.
  /// `short` (the player bar): while casting the chip shows the device's name only, beside
  /// the cast mark that already says "playing on"; the sentence stays the status and the
  /// tooltip. The other phases keep their sentence, which says what is happening.
  /// `waiting` (the mini player, T68): while casting, the device starting or buffering
  /// ("Starting on <device>…", `castStart`) in place of "Playing on <device>"; the bar
  /// says it beside its time instead.
  let {
    view,
    onstop,
    short = false,
    waiting = null,
  }: { view: CastView; onstop: (device: string) => void; short?: boolean; waiting?: string | null } = $props();

  const LINES: Record<CastView["phase"], MessageKey> = {
    connecting: "cast.strip.connecting",
    casting: "cast.strip.casting",
    reconnecting: "cast.strip.reconnecting",
    stopping: "cast.strip.stopping",
  };

  const name = $derived(view.device.name);
  const held = $derived(view.phase === "casting" && !short ? waiting : null);
  const line = $derived(held ?? t(LINES[view.phase], { device: name }));
  const stopLabel = $derived(t("cast.stopCasting", { device: name }));
  const nameOnly = $derived(short && view.phase === "casting");
</script>

<div
  class="cast-strip"
  class:waiting={view.phase !== "casting" || held !== null}
  class:stoppable={view.phase !== "connecting"}
  title={line}
>
  <Icon name="cast" size={16} />
  {#if nameOnly}
    <span class="text" aria-hidden="true">{name}</span>
    <span class="sr" role="status">{line}</span>
  {:else}
    <span class="text" role="status">{line}</span>
  {/if}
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
      <span class="stop-glyph" aria-hidden="true"><Icon name="square" size={11} /></span>
      <span class="stop-label">{t("cast.stop")}</span>
    </button>
  {/if}
</div>

<style>
  /* A pill of the quality plate's build (32px, 16px radius, hairline), washed in the
     accent, sized to sit with the transport (T68): the cast mark, the text in 13px
     with an ellipsis, and *Stop* as a flat 24px key inside its right end. */
  .cast-strip {
    position: relative;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    max-width: 100%;
    height: 32px;
    padding: 0 14px 0 11px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    border-radius: 16px;
    background: color-mix(in srgb, var(--accent) 10%, var(--surface-1));
    color: var(--text);
    font-size: 13px;
    font-weight: 600;
    white-space: nowrap;
  }
  .cast-strip.stoppable {
    padding-right: 3px;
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
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .stop {
    display: inline-grid;
    flex: none;
    place-items: center;
    height: 24px;
    padding: 0 12px;
    border-radius: 12px;
    background: var(--surface-3);
    color: var(--text);
    font-size: 12px;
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
     the text (the device's name while casting) ellipsizes first; below 184px it leaves
     the eye (it stays the status and the tooltip) and *Stop* turns to its glyph, a 24px
     round key: 10 + 16 + 7 + 24 + 3 + the border, 62px. The bar holds the slot at 64px
     or more, so the compact chip is the floor; the rule below 64px is only a guard. */
  @container cast (width < 184px) {
    .cast-strip {
      gap: 7px;
      padding: 0 10px;
    }
    .cast-strip.stoppable {
      padding-right: 3px;
    }
    .text {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip-path: inset(50%);
    }
    .stop {
      width: 24px;
      padding: 0;
    }
    .stop-glyph {
      display: inline-grid;
    }
    .stop-label {
      display: none;
    }
  }
  @container cast (width < 64px) {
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
