<script lang="ts" generics="T extends string">
  /// A page's section tabs (DESIGN §2.18): a row of text buttons over a hairline, the current one
  /// underlined in the accent. The underline slides to the next tab (transform only; it scales
  /// from a fixed width, from its left end). Each tab is a route, so this is navigation with
  /// `aria-current`, not a tab list. Spacing around it is the caller's.
  let {
    items,
    current,
    label,
    onselect,
  }: {
    items: readonly { id: T; label: string }[];
    current: T;
    /// The navigation's accessible name.
    label: string;
    onselect: (id: T) => void;
  } = $props();

  /// The underline's own width; it scales to the tab's.
  const BASE = 100;
  let row = $state<HTMLElement | null>(null);
  let line = $state<{ left: number; width: number } | null>(null);
  /// Off for the first placement, so the line never flies in on mount.
  let glide = $state(false);

  // Follows the current tab, and the buttons' sizes through resize and font swaps.
  $effect(() => {
    const el = row;
    const active = el?.querySelector<HTMLElement>(`[data-tab="${current}"]`);
    if (!el || !active) return;
    const place = () => (line = { left: active.offsetLeft, width: active.offsetWidth });
    place();
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place);
    for (const button of el.querySelectorAll("button")) observer?.observe(button);
    const ready = requestAnimationFrame(() => (glide = true));
    return () => {
      observer?.disconnect();
      cancelAnimationFrame(ready);
    };
  });
</script>

<nav class="tabs" aria-label={label} bind:this={row}>
  {#each items as item (item.id)}
    <button
      class="tab"
      class:active={current === item.id}
      data-tab={item.id}
      aria-current={current === item.id ? "page" : undefined}
      onclick={() => onselect(item.id)}
    >{item.label}</button>
  {/each}
  {#if line && line.width > 0}
    <span
      class="underline"
      class:glide
      aria-hidden="true"
      style:transform="translateX({line.left}px) scaleX({line.width / BASE})"
    ></span>
  {/if}
</nav>

<style>
  .tabs {
    position: relative;
    display: flex;
    flex-wrap: wrap;
    gap: 4px 26px;
    border-bottom: 1px solid var(--line);
  }
  .tab {
    height: 38px;
    padding: 0 2px;
    color: var(--text-muted);
    font-size: 14px;
    font-weight: 600;
  }
  .tab:hover,
  .tab.active {
    color: var(--text);
  }
  .underline {
    position: absolute;
    bottom: -1px;
    left: 0;
    width: 100px;
    height: 2px;
    border-radius: 2px;
    background: var(--accent);
    transform-origin: 0 50%;
    pointer-events: none;
  }
  .underline.glide {
    transition: transform var(--dur-state) var(--ease-in-out);
  }
  /* Windows contrast themes (A-3): the line in the selection colour. */
  @media (forced-colors: active) {
    .underline {
      background: Highlight;
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .underline.glide {
      transition: none;
    }
  }
</style>
