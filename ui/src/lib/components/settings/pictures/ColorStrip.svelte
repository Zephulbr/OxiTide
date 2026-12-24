<script lang="ts">
  import type { AccentSource } from "../../../api";
  import { tierLabel } from "../../../quality";
  import Icon from "../../Icon.svelte";

  /// A few of the interface's parts in one accent: a title, the quality label (`tier`) and the
  /// seek bar. The square says where the colour comes from. The cover is a fixed two-colour
  /// stand-in (the two source tokens, which every theme has), so the tiles stay told apart
  /// whatever is playing.
  let { source, main, tier }: { source: AccentSource; main: string; tier: string } = $props();
</script>

<span class="strip" style:--main={main} style:--tier={tier}>
  <span class="from {source}">
    {#if source === "system"}<Icon name="monitor" size={16} />{/if}
  </span>
  <span class="lines"></span>
  <span class="tier">{tierLabel("max")}</span>
  <span class="seek"></span>
</span>

<style>
  .strip {
    display: grid;
    grid-template-columns: 26px 1fr auto;
    align-items: center;
    gap: 4px 8px;
    padding: 9px 8px;
    border-radius: 6px;
    background: var(--bg);
    box-shadow: 0 0 0 1px var(--line);
  }
  .from {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 4px;
  }
  .cover {
    background: linear-gradient(135deg, var(--source-local) 35%, var(--source-tidal));
  }
  .system {
    box-shadow: inset 0 0 0 1px var(--line);
    color: var(--main);
  }
  .custom {
    border-radius: 50%;
    background: conic-gradient(
      in oklch longer hue,
      oklch(0.75 0.13 0),
      oklch(0.75 0.13 360)
    );
  }
  .oxitide {
    border-radius: 50%;
    background: var(--accent-brand);
  }
  .lines {
    display: grid;
    gap: 4px;
    min-width: 0;
  }
  .lines::before,
  .lines::after {
    content: "";
    height: 5px;
    border-radius: 2px;
  }
  .lines::before {
    width: 80%;
    background: var(--main);
  }
  .lines::after {
    width: 50%;
    background: var(--text-muted);
    opacity: 0.5;
  }
  .tier {
    color: var(--tier);
    font-size: 9.5px;
    font-weight: 800;
    letter-spacing: 0.06em;
    line-height: 1;
  }
  .seek {
    grid-column: 1 / -1;
    height: 3px;
    margin-top: 3px;
    border-radius: 2px;
    background: linear-gradient(90deg, var(--main) 58%, var(--line) 58%);
  }
</style>
