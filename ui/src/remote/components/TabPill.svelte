<script lang="ts">
  import Icon, { type IconName } from "../../lib/components/Icon.svelte";
  import { useFrame } from "../context";
  import { clamp, PILL, smooth } from "../dock";
  import { t, type RemoteKey } from "../i18n.svelte";
  import type { Tab } from "../routes";

  /// The three tabs (RM2-D4): a floating glass pill. The plate under the chosen one follows a finger that swipes
  /// the page sideways.
  let {
    /// The tab that is open already was tapped: back to the top of its page.
    onagain,
  }: { onagain: (tab: Tab) => void } = $props();

  const { nav, shell } = useFrame();

  const TABS: { id: Tab; label: RemoteKey; icon: IconName }[] = [
    { id: "home", label: "tab.home", icon: "home" },
    { id: "explore", label: "feed.explore", icon: "search" },
    { id: "library", label: "tab.library", icon: "library" },
  ];
  const hrefOf = (tab: Tab) => (tab === "home" ? `#/${nav.feed}` : `#/${tab}`);

  let pill = $state<HTMLElement | null>(null);
  let plate = $state<HTMLElement | null>(null);

  $effect(() => {
    if (!pill || !plate) return;
    const [nodePill, nodePlate] = [pill, plate];
    return shell.watch(() => {
      const open = shell.player.at;
      const sunk = smooth(0, 0.75, shell.away.at);
      nodePill.style.transform = `translateY(${(open * 84 + sunk * 80).toFixed(1)}px)`;
      nodePill.style.opacity = ((1 - smooth(0, 0.6, open)) * (1 - smooth(0.5, 1, sunk))).toFixed(3);
      nodePill.style.pointerEvents = sunk > 0.5 ? "none" : "";
      nodePlate.style.transform = `translateX(${(clamp(shell.tab.at, 0, 2) * PILL.tab).toFixed(1)}px)`;
    });
  });

  function choose(event: MouseEvent, tab: Tab) {
    event.preventDefault();
    if (nav.tab === tab && !nav.top && nav.open.length === 0) onagain(tab);
    else nav.toTab(hrefOf(tab));
  }
</script>

<nav class="tabs glass" bind:this={pill} aria-label={t("tab.sections")}>
  <i class="plate" bind:this={plate}></i>
  {#each TABS as tab (tab.id)}
    <a
      href={hrefOf(tab.id)}
      class:active={nav.tab === tab.id}
      aria-current={nav.tab === tab.id ? "page" : undefined}
      aria-label={t(tab.label)}
      title={t(tab.label)}
      onclick={(event) => choose(event, tab.id)}
    >
      <Icon name={tab.icon} size={24} />
    </a>
  {/each}
</nav>

<style>
  .tabs {
    --fill: var(--remote-glass-thin);
    --spot: 42px;
    position: absolute;
    left: 50%;
    bottom: 10px;
    width: 274px;
    height: 60px;
    margin-left: -137px;
    display: flex;
    /* With the glass's own edge of 1: 4 on every side of the plate. */
    padding: 0 3px;
    border-radius: 999px;
    pointer-events: auto;
    touch-action: none;
  }
  .plate {
    position: absolute;
    left: 3px;
    top: 3px;
    bottom: 3px;
    width: 88px;
    border-radius: 999px;
  }
  a {
    position: relative;
    flex: 1;
    display: grid;
    place-items: center;
    color: var(--text);
    opacity: 0.86;
    transition: color var(--dur-state) var(--ease-enter);
  }
  a.active {
    color: color-mix(in srgb, var(--accent) 58%, var(--text));
    opacity: 1;
  }
  a :global(svg) {
    transition: transform var(--dur-micro) var(--ease-enter);
  }
  a:active :global(svg) {
    transform: scale(0.88);
  }
  a:focus-visible {
    border-radius: 999px;
    outline-offset: -5px;
  }
  @media (forced-colors: active) {
    .plate {
      border: 2px solid Highlight;
    }
  }
</style>
