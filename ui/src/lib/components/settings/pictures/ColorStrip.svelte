<script lang="ts">
  import type { DynamicColorMode } from "../../../appearance.svelte";
  import { tierLabel } from "../../../quality";

  /// What each Dynamic color choice takes from a cover: Full its first colour and its second
  /// (the quality labels), Accent-only the first, Off none. The cover is a fixed two-colour
  /// stand-in (the two source tokens, which every theme has), so the three stay told apart
  /// whatever is playing and whichever is on.
  let { color }: { color: DynamicColorMode } = $props();
</script>

<span class="strip {color}">
  <span class="cover"></span>
  <span class="lines"></span>
  <span class="tier">{tierLabel("max")}</span>
  <span class="seek"></span>
</span>

<style>
  .strip {
    --first: var(--source-local);
    --second: var(--source-tidal);
    --main: var(--first);
    --tier: var(--accent-brand);
    display: grid;
    grid-template-columns: 26px 1fr auto;
    align-items: center;
    gap: 4px 8px;
    padding: 9px 8px;
    border-radius: 6px;
    background: var(--bg);
    box-shadow: 0 0 0 1px var(--line);
  }
  .strip.full {
    --tier: var(--second);
  }
  .strip.off {
    --main: var(--accent-brand);
  }
  .cover {
    width: 26px;
    height: 26px;
    border-radius: 4px;
    background: linear-gradient(135deg, var(--first) 35%, var(--second));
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