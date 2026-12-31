<script lang="ts">
  import Icon from "../../lib/components/Icon.svelte";
  import { useRemote } from "../context";
  import { t } from "../i18n.svelte";

  /// The top of a page that is not a tab (RM2-D8): the way back on a piece of glass and, once the page's own title has
  /// gone up under it, that title. What there is to press is at the bottom (`KeyBar.svelte`).
  let { title, past = false }: { title: string; past?: boolean } = $props();

  const { actions } = useRemote();
</script>

<div class="bar" class:past>
  <i class="shade"></i>
  <span class="piece glass">
    <button class="icon-btn back" aria-label={t("common.back")} onclick={() => actions.back()}>
      <Icon name="chevron-left" size={24} />
    </button>
  </span>
  <!-- The heading itself says it to a screen reader. -->
  <strong class="name ellipsis" aria-hidden="true">{title}</strong>
</div>

<style>
  .bar {
    position: sticky;
    top: calc(8px + env(safe-area-inset-top) + var(--banner, 0px));
    z-index: 5;
    display: flex;
    align-items: center;
    gap: 12px;
    height: 52px;
    margin: -4px -6px 0;
    /* Beside the glass the page is what a finger meets. */
    pointer-events: none;
  }
  .shade {
    position: absolute;
    inset: calc(-8px - env(safe-area-inset-top)) -10px -26px;
    z-index: -1;
    /* Dense as far down as the title goes: a song's title under it must not be read through it. */
    background: linear-gradient(
      color-mix(in srgb, var(--remote-shade) 97%, transparent) 50%,
      color-mix(in srgb, var(--remote-shade) 62%, transparent) 72%,
      transparent
    );
    opacity: 0;
    transition: opacity var(--dur-state) var(--ease-enter);
  }
  .past .shade {
    opacity: 1;
  }
  .piece {
    --fill: color-mix(in srgb, var(--accent) 6%, var(--glass-fill));
    --spot: 26px;
    flex: none;
    display: grid;
    place-items: center;
    width: 52px;
    height: 52px;
    border-radius: 999px;
    pointer-events: auto;
  }
  .piece .icon-btn {
    width: 50px;
    height: 50px;
    color: var(--text);
  }
  .name {
    flex: 1;
    min-width: 0;
    /* As much at the right as the glass takes at the left, so that it is in the middle of the page. */
    margin-right: 64px;
    text-align: center;
    font-size: 16px;
    font-weight: 700;
    letter-spacing: -0.01em;
    opacity: 0;
    translate: 0 8px;
    transition:
      opacity var(--dur-state) var(--ease-enter),
      translate 0.24s cubic-bezier(0.2, 0.7, 0.3, 1);
  }
  .past .name {
    opacity: 1;
    translate: none;
  }
  @media (prefers-reduced-motion: reduce) {
    .name {
      transition: none;
    }
  }
</style>