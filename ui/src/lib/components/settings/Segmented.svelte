<script lang="ts" generics="T extends string">
  import { tick, untrack } from "svelte";
  import { appearance } from "../../appearance.svelte";
  import { plateAt, slidePlate } from "../../navMotion";
  import Icon, { type IconName } from "../Icon.svelte";

  /// The one choice control for 2–4 mutually exclusive options (DESIGN §2.18): the Track look,
  /// a recessed track with a raised, accent-washed plate under the chosen option that slides to
  /// the next one (transform only). A radio group with a roving tab stop: Tab reaches the chosen option
  /// (the first while none is), and the arrows, Home and End move and choose, never reaching the
  /// global transport shortcuts. Keeps the `.segmented` + `.active` hooks the Rack skin restyles
  /// as light-bar keys. `value` null chooses none (a mixed state, as the picker's duplicates).
  let {
    value,
    options,
    label,
    onchange,
    disabled = false,
    size = "regular",
  }: {
    value: T | null;
    options: { value: T; label: string; icon?: IconName; hint?: string }[];
    label: string;
    onchange: (value: T) => void;
    disabled?: boolean;
    /// Regular for Settings and pages; small for tight spots; medium, the small type with more
    /// room (the sidebar's Arrange).
    size?: "regular" | "medium" | "small";
  } = $props();

  let track = $state<HTMLElement | null>(null);
  const chosen = $derived(options.findIndex((option) => option.value === value));
  /// The option Tab reaches: the chosen one, else the first.
  const stop = $derived(chosen < 0 ? 0 : chosen);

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
    const keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"];
    if (!keys.includes(event.key) || disabled) return;
    event.preventDefault();
    event.stopPropagation();
    const count = options.length;
    const at = stop;
    let next = at;
    if (event.key === "Home") next = 0;
    else if (event.key === "End") next = count - 1;
    else next = (at + (event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 1) + count) % count;
    const option = options[next];
    if (!option) return;
    if (option.value !== value) onchange(option.value);
    await tick();
    track?.querySelectorAll<HTMLElement>("[role=radio]")[next]?.focus();
  }
</script>

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div class="segmented" class:small={size === "small"} class:medium={size === "medium"} role="radiogroup" aria-label={label} aria-disabled={disabled || undefined} onkeydown={onKeydown} bind:this={track}>
  {#each options as option, i (option.value)}
    {@const active = i === chosen}
    <button
      type="button"
      role="radio"
      class:active
      aria-checked={active}
      tabindex={i === stop ? 0 : -1}
      {disabled}
      title={option.hint}
      onclick={() => {
        if (option.value !== value) onchange(option.value);
      }}
    >
      {#if active}<span class="plate" data-plate aria-hidden="true"></span>{/if}
      {#if option.icon}<Icon name={option.icon} size={size === "regular" ? 14 : 12} />{/if}
      {option.label}
    </button>
  {/each}
</div>

<style>
  /* The track: a shaded well set into its surface (the sunken / raised pair, DESIGN §2.1). The
     plate sits 1px higher than centred: its drop shadow fills the gap under it and the well's
     shade widens the gap over it, so a true centre reads low (owner, 2026-12-17). */
  .segmented {
    display: inline-flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 2px 3px 4px;
    border-radius: calc(var(--radius-control) + 3px);
    background: var(--surface-sunken);
    box-shadow: var(--shadow-sunken);
  }
  .segmented.small {
    padding: 1px 2px 3px;
    border-radius: calc(var(--radius-control) + 2px);
  }
  button {
    position: relative;
    isolation: isolate;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 5px 12px;
    border-radius: var(--radius-control);
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
  }
  .small button,
  .medium button {
    gap: 4px;
    padding: 3px 8px;
    border-radius: calc(var(--radius-control) - 1px);
    font-size: 11.5px;
    font-weight: 700;
  }
  /* Medium: the regular track, the small type, and 4px 11px options (Arrange's picks,
     2026-12-18: the small options felt cramped there). */
  .medium button {
    padding: 4px 11px;
  }
  button:hover:not(.active):not(:disabled) {
    color: var(--text);
  }
  button.active {
    color: var(--text);
    font-weight: 600;
  }
  .small button.active,
  .medium button.active {
    font-weight: 700;
  }
  button.active :global(svg) {
    color: var(--accent);
  }
  button:disabled {
    opacity: 0.5;
  }
  /* The plate under the chosen option: the raised surface with a 16% accent wash over it (owner,
     2026-12-16: it reads on Settings' light glass cards, where a neutral plate was faint), and the
     raised shadow. Never a glow. */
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
  /* Windows contrast themes (A-3): the plate is a background forcing would blank, so the chosen
     option takes the system selection colours and the track a frame. */
  @media (forced-colors: active) {
    .segmented {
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
    button.active :global(svg) {
      color: HighlightText;
    }
  }
</style>
