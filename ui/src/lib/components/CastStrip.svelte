<script lang="ts">
  import type { CastView } from "../cast.svelte";
  import { t, type MessageKey } from "../i18n.svelte";
  import Icon from "./Icon.svelte";

  /// The casting strip (spec §5.8): "Playing on <device>" with *Stop*, and the phases
  /// around it. The player bar draws it above its controls; the mini player under the
  /// track. Its own box takes no pointer, so the seek under it stays reachable.
  let { view, onstop }: { view: CastView; onstop: (device: string) => void } = $props();

  const LINES: Record<CastView["phase"], MessageKey> = {
    connecting: "cast.strip.connecting",
    casting: "cast.strip.casting",
    reconnecting: "cast.strip.reconnecting",
    stopping: "cast.strip.stopping",
  };

  const name = $derived(view.device.name);
</script>

<div class="cast-strip">
  <span class="chip" class:waiting={view.phase !== "casting"} class:stoppable={view.phase !== "connecting"}>
    <Icon name="cast" size={14} />
    <span class="text" role="status" title={t(LINES[view.phase], { device: name })}>
      {t(LINES[view.phase], { device: name })}
    </span>
    {#if view.phase !== "connecting"}
      <button
        type="button"
        class="stop"
        disabled={view.phase === "stopping"}
        aria-label={t("cast.stopCasting", { device: name })}
        onclick={() => onstop(name)}
      >{t("cast.stop")}</button>
    {/if}
  </span>
</div>

<style>
  .cast-strip {
    display: flex;
    justify-content: center;
    /* At the foot of the bar's strip row, clear of the seek line at the top edge. */
    align-self: end;
    min-width: 0;
    padding: 0 16px;
    pointer-events: none;
  }
  /* Above the seek's hit area, which reaches down from the bar's top edge. */
  .chip {
    position: relative;
    z-index: 2;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    max-width: 100%;
    height: 24px;
    padding: 0 12px 0 10px;
    border: 1px solid color-mix(in srgb, var(--accent) 45%, transparent);
    border-radius: 12px;
    background: color-mix(in srgb, var(--accent) 12%, var(--surface-float));
    color: var(--text);
    font-size: 12px;
    font-weight: 600;
    pointer-events: auto;
  }
  .chip.stoppable {
    padding-right: 3px;
  }
  .chip :global(svg) {
    flex: none;
    color: var(--accent);
  }
  .chip.waiting :global(svg) {
    color: var(--text-muted);
  }
  .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stop {
    flex: none;
    height: 18px;
    padding: 0 10px;
    border-radius: 9px;
    background: var(--surface-3);
    color: var(--text);
    font-size: 11px;
    font-weight: 700;
  }
  .stop:hover:not(:disabled) {
    background: var(--accent);
    color: var(--on-accent);
  }
  .stop:disabled {
    color: var(--text-muted);
    cursor: default;
  }
  @media (forced-colors: active) {
    .stop {
      border: 1px solid ButtonText;
    }
  }
</style>
