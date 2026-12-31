<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { Source } from "../sources.svelte";

  /// TIDAL or the PC's own files, in the bar at the bottom. The same well as in Explore's search bar.
  let { source, onpick }: { source: Source; onpick: (source: Source) => void } = $props();
</script>

<div class="source well" class:local={source === "local"} role="group" aria-label={t("source.label")}>
  <i class="plate"></i>
  <button type="button" class:on={source === "tidal"} aria-pressed={source === "tidal"} onclick={() => onpick("tidal")}>
    <span class="ellipsis">TIDAL</span>
  </button>
  <button type="button" class:on={source === "local"} aria-pressed={source === "local"} onclick={() => onpick("local")}>
    <span class="ellipsis">{t("source.local")}</span>
  </button>
</div>

<style>
  .source {
    position: relative;
    display: flex;
    width: 100%;
    height: 42px;
    padding: 0 3px;
    border-radius: 999px;
  }
  .plate {
    position: absolute;
    left: 3px;
    top: 3px;
    bottom: 3px;
    width: calc(50% - 3px);
    border-radius: 999px;
    transition: transform 0.26s cubic-bezier(0.2, 0, 0, 1);
  }
  .local .plate {
    transform: translateX(100%);
  }
  button {
    position: relative;
    flex: 1 1 0;
    min-width: 0;
    padding: 0 4px;
    font-size: 13.5px;
    font-weight: 650;
    color: var(--text-soft);
    transition: color var(--dur-state) var(--ease-enter);
  }
  /* The finger gets 44. */
  button::after {
    content: "";
    position: absolute;
    inset: -1px 0;
  }
  span {
    display: block;
  }
  .on {
    color: var(--text);
  }
  button:focus-visible {
    border-radius: 999px;
    outline-offset: -4px;
  }
  @media (prefers-reduced-motion: reduce) {
    .plate {
      transition: none;
    }
  }
  @media (forced-colors: active) {
    .plate {
      border: 2px solid Highlight;
    }
  }
</style>