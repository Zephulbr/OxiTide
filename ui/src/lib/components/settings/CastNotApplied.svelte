<script lang="ts">
  import { t } from "../../i18n.svelte";
  import Icon from "../Icon.svelte";

  /// At the top of a settings card whose processing a cast leaves out (spec §5.4): the
  /// device plays TIDAL's stream itself. The settings stay as they are, and usable.
</script>

<p class="cast-off"><Icon name="cast" size={14} />{t("cast.notApplied")}</p>

<style>
  .cast-off {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 9px 18px;
    border-bottom: 1px solid var(--line);
    background: color-mix(in srgb, var(--accent) 7%, transparent);
    color: var(--text);
    font-size: 12.5px;
    font-weight: 600;
  }
  .cast-off :global(svg) {
    flex: none;
    color: var(--accent);
  }
</style>
