<script lang="ts">
  import { t } from "../i18n.svelte";
  import type { Source } from "../sources.svelte";

  /// TIDAL or the PC's own files, where both are there.
  let { source, onpick }: { source: Source; onpick: (source: Source) => void } = $props();
</script>

<div class="seg well" role="group" aria-label={t("source.label")}>
  <button class:plate={source === "tidal"} aria-pressed={source === "tidal"} onclick={() => onpick("tidal")}>TIDAL</button>
  <button class:plate={source === "local"} aria-pressed={source === "local"} onclick={() => onpick("local")}>
    {t("source.local")}
  </button>
</div>
