<script lang="ts" generics="T extends string">
  import { tick, untrack, type Snippet } from "svelte";
  import { appearance } from "../../appearance.svelte";
  import { choiceKey } from "../../choiceKeys";
  import { plateAt, slidePlate } from "../../navMotion";

  /// The choice control (`Segmented`) with a picture over each option's name (SP-D9): for a look
  /// that words describe badly. The same radio group, roving tab stop, keys, well and sliding
  /// plate. The pictures are hidden from assistive tech; an option's `hint` is its tooltip and
  /// its description there.
  let {
    value,
    options,
    label,
    onchange,
    picture,
    compact = false,
  }: {
    value: T;
    options: { value: T; label: string; hint?: string }[];
    label: string;
    onchange: (value: T) => void;
    picture: Snippet<[T]>;
    /// Tiles of a set, small width that sit at the row's end; else they share the row's width.
    compact?: boolean;
  } = $props();

  let track = $state<HTMLElement | null>(null);
  /// The option Tab reaches: the chosen one, else the first.
  const stop = $derived(Math.max(0, options.findIndex((option) => option.value === value)));

  // The plate slides from where it was when the choice changes.
  let before: DOMRect | null = null;
  $effect.pre(() => {
    void value;
    untrack(() => (before = plateAt(track)));
  });
  $effect(() => {
    void value;
    untrack(() => {
      slidePlate(track, before, appearance.navMotion);
      before = null;
    });
  });

  async function onKeydown(event: KeyboardEvent) {
    const next = choiceKey(event.key, stop, options.length);
    if (next === null) return;
    event.preventDefault();
    event.stopPropagation();
    const option = options[next];
    if (!option) return;
    if (option.value !== value) onchange(option.value);
    await tick();
    track?.querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
  }
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
  class="tiles"
  class:compact
  style:--count={options.length}
  role="radiogroup"
  aria-label={label}
  onkeydown={onKeydown}
  bind:this={track}
>
  {#each options as option, i (option.value)}
    {@const active = option.value === value}
    <button
      type="button"
      role="radio"
      class:active
      aria-checked={active}
      tabindex={i === stop ? 0 : -1}
      title={option.hint}
      onclick={() => {
        if (option.value !== value) onchange(option.value);
      }}
    >
      {#if active}<span class="plate" data-plate aria-hidden="true"></span>{/if}
      <span class="picture" aria-hidden="true">{@render picture(option.value)}</span>
      <span>{option.label}</span>
    </button>
  {/each}
</div>

<style>
  /* The choice control's well, wide enough for pictures; the plate's gaps are its gaps. */
  .tiles {
    display: grid;
    flex: 1 1 100%;
    grid-template-columns: repeat(var(--count), minmax(0, 1fr));
    gap: 6px;
    min-width: 0;
    padding: 5px 5px 7px;
    border-radius: calc(var(--radius-control) + 5px);
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .compact {
    flex: 0 1 auto;
    grid-template-columns: repeat(var(--count), minmax(0, 104px));
  }
  button {
    position: relative;
    isolation: isolate;
    display: grid;
    align-content: start;
    gap: 6px;
    min-width: 0;
    padding: 6px 6px 5px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 500;
    text-align: center;
    overflow-wrap: anywhere;
  }
  button:hover:not(.active) {
    background: var(--surface-1);
    color: var(--text);
  }
  button.active {
    color: var(--text);
    font-weight: 600;
  }
  .picture {
    display: block;
    min-width: 0;
  }
  /* `Segmented`'s plate. */
  .plate {
    position: absolute;
    inset: 0;
    z-index: -1;
    border-radius: inherit;
    background:
      linear-gradient(color-mix(in srgb, var(--accent) 16%, transparent), color-mix(in srgb, var(--accent) 16%, transparent)),
      var(--surface-raised);
    box-shadow: var(--shadow-raised);
    pointer-events: none;
  }
  /* Windows contrast themes (A-3): as the choice control; the pictures keep their own colours. */
  @media (forced-colors: active) {
    .tiles {
      outline: 1px solid GrayText;
    }
    .plate {
      display: none;
    }
    button.active {
      forced-color-adjust: none;
      background: Highlight;
      color: HighlightText;
    }
    .picture {
      forced-color-adjust: none;
    }
  }
</style>