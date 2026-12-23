<script lang="ts">
  import { onMount } from "svelte";
  import { OTHER_SECTION, SECTION_KEYS } from "../artistSort";
  import { dialogs } from "../dialogs.svelte";
  import { focusTrap } from "../focusTrap";
  import { t } from "../i18n.svelte";
  import { portal } from "../portal";
  import Icon from "./Icon.svelte";

  /// The name index's jump: every section as one big letter, four across, opened over
  /// the index from a section's letter. "#" first, A to Z, the globe last: always the
  /// same 28 keys, so each sits in the same place every time. A section with no artists
  /// fades and cannot be picked; each key carries its count; the section it opened from
  /// takes the accent. Arrows move, Enter picks, Esc closes.
  let {
    counts,
    current,
    rect,
    onPick,
    onClose,
  }: {
    counts: ReadonlyMap<string, number>;
    current: string;
    /// Where it opens, in the viewport: the index column's visible part.
    rect: { left: number; top: number; width: number; height: number };
    onPick: (section: string) => void;
    onClose: () => void;
  } = $props();

  const COLUMNS = 4;
  let grid = $state<HTMLElement | null>(null);
  let panel = $state<HTMLElement | null>(null);

  $effect(() => dialogs.register());

  /// The words a screen reader gives a key: the section, and how many artists it has.
  function label(section: string): string {
    const name =
      section === "#"
        ? t("artists.section.numbers")
        : section === OTHER_SECTION
          ? t("artists.section.other")
          : section;
    return t("artists.jumpKey", { section: name, count: counts.get(section) ?? 0 });
  }

  function keyAt(index: number): HTMLButtonElement | undefined {
    return grid?.querySelectorAll<HTMLButtonElement>("button")[index];
  }

  onMount(() => {
    const start = SECTION_KEYS.indexOf(current);
    const key = keyAt(start);
    if (key && !key.disabled) key.focus({ preventScroll: true });
  });

  /// Moves the focus by `step` keys, past the ones that cannot be picked.
  function move(from: number, step: number) {
    for (let i = from + step; i >= 0 && i < SECTION_KEYS.length; i += step) {
      const key = keyAt(i);
      if (key && !key.disabled) {
        key.focus();
        return;
      }
    }
  }

  function onKeydown(event: KeyboardEvent) {
    const keys = [...(grid?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const at = keys.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    const steps: Record<string, number> = {
      ArrowRight: 1,
      ArrowLeft: -1,
      ArrowDown: COLUMNS,
      ArrowUp: -COLUMNS,
    };
    if (event.key in steps) {
      event.preventDefault();
      move(at, steps[event.key]);
    } else if (event.key === "Home") {
      event.preventDefault();
      move(-1, 1);
    } else if (event.key === "End") {
      event.preventDefault();
      move(keys.length, -1);
    }
  }
</script>

<svelte:window
  onkeydown={(event) => {
    if (event.key === "Escape") {
      event.preventDefault();
      onClose();
    }
  }}
  onmousedown={(event) => {
    if (!panel || !(event.target instanceof Node) || panel.contains(event.target)) return;
    onClose();
  }}
  onresize={onClose}
/>

<div
  class="picker"
  use:portal
  use:focusTrap
  bind:this={panel}
  role="dialog"
  aria-modal="true"
  aria-label={t("artists.jumpTo")}
  tabindex="-1"
  style:left="{rect.left}px"
  style:top="{rect.top}px"
  style:width="{rect.width}px"
  style:height="{rect.height}px"
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="keys" bind:this={grid} onkeydown={onKeydown}>
    {#each SECTION_KEYS as section (section)}
      {@const count = counts.get(section) ?? 0}
      <button
        type="button"
        class="key"
        class:on={section === current}
        disabled={count === 0}
        aria-label={label(section)}
        onclick={() => onPick(section)}
      >
        <span class="glyph">
          {#if section === OTHER_SECTION}<Icon name="globe" size={34} />{:else}{section}{/if}
        </span>
        <small class="tnum">{count > 0 ? count : ""}</small>
      </button>
    {/each}
  </div>
</div>

<style>
  /* Over the index's visible part, the list behind it blurred and dimmed. */
  .picker {
    position: fixed;
    z-index: 10;
    display: grid;
    place-items: center;
    overflow: auto;
    border: 1px solid var(--line);
    border-radius: var(--radius-sheet);
    background: color-mix(in srgb, var(--bg) 80%, transparent);
    backdrop-filter: blur(6px) var(--glass-frost,);
    animation: picker-in var(--dur-state) var(--ease-enter);
  }
  @keyframes picker-in {
    from {
      opacity: 0;
      transform: scale(0.98);
    }
  }
  .picker:focus {
    outline: none;
  }
  .keys {
    display: grid;
    grid-template-columns: repeat(4, 62px);
    gap: 2px 6px;
    padding: 12px 0;
  }
  .key {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 4px;
    height: 64px;
    border-radius: 12px;
    color: var(--text);
  }
  /* The index's own letters, zoomed out. */
  .glyph {
    display: grid;
    place-items: center;
    height: 36px;
    font-family: var(--font-display);
    font-size: 40px;
    font-weight: 800;
    line-height: 0.9;
    letter-spacing: -0.02em;
  }
  small {
    min-height: 13px;
    font-size: 11px;
    font-weight: 650;
    line-height: 13px;
    color: var(--text-muted);
  }
  .key:hover:not(:disabled) {
    background: var(--surface-2);
  }
  .key:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .key:disabled {
    color: color-mix(in srgb, var(--text) 16%, transparent);
  }
  .key.on {
    color: var(--accent);
  }
  .key.on small {
    color: color-mix(in srgb, var(--accent) 75%, transparent);
  }
  @media (prefers-reduced-motion: reduce) {
    .picker {
      animation: none;
    }
  }
  @media (forced-colors: active) {
    .key.on {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
