<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { ScopeOption } from "../searchScope.svelte";

  /// Explore's search scope (UP-D1): a lip hanging from the search field, moulded
  /// from the field's own fill, with a thumb in the picked source's colour that
  /// slides between the options. The thumb's place is CSS (equal columns, an
  /// index), never a measured width. Keeps the `.segmented` + `.active` hooks the
  /// Rack skin restyles as light-bar keys. Arrow keys move focus between options
  /// and never reach the global transport shortcuts.
  let {
    value,
    options,
    label,
    onchange,
  }: {
    value: string;
    options: ScopeOption[];
    label: string;
    onchange: (value: string) => void;
  } = $props();

  const at = $derived(Math.max(0, options.findIndex((option) => option.value === value)));
  const tone = $derived(options[at]?.tone ?? "all");

  function onKeydown(event: KeyboardEvent) {
    const keys = ["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End"];
    if (!keys.includes(event.key)) return;
    const group = event.currentTarget as HTMLElement;
    const buttons = [...group.querySelectorAll<HTMLButtonElement>("button")];
    const from = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (from < 0) return;
    event.preventDefault();
    event.stopPropagation();
    let next = from;
    if (event.key === "Home") next = 0;
    else if (event.key === "End") next = buttons.length - 1;
    else next = (from + (event.key === "ArrowLeft" || event.key === "ArrowUp" ? -1 : 1) + buttons.length) % buttons.length;
    buttons[next]?.focus();
  }
</script>

<div class="lip" data-source-tone={tone}>
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div class="segmented keys" role="group" aria-label={label} onkeydown={onKeydown} style:--n={options.length} style:--at={at}>
    <span class="thumb" aria-hidden="true"></span>
    {#each options as option (option.value)}
      <button
        type="button"
        class:active={option.value === value}
        aria-pressed={option.value === value}
        onclick={() => onchange(option.value)}
      >
        <Icon name={option.icon} size={14} />
        {option.label}
      </button>
    {/each}
  </div>
</div>

<style>
  /* The lip: the field's fill and hairline on three sides, its top on the
     field's bottom edge, with a concave fillet on each side so it reads as
     one piece with the field. The page sets `--lip-fill` and `--lip-line` to
     the field's hover and focus fills, so the two stay one object. */
  .lip {
    --fill: var(--lip-fill, var(--surface-2));
    --edge: var(--lip-line, var(--line));
    --fillet: 9px;
    position: relative;
    display: flex;
    padding: 4px 5px 5px;
    border: 1px solid var(--edge);
    border-top: 0;
    border-radius: 0 0 16px 16px;
    background: var(--fill);
    transition:
      background var(--dur-state) var(--ease-enter),
      border-color var(--dur-state) var(--ease-enter);
  }
  .lip::before,
  .lip::after {
    content: "";
    position: absolute;
    top: 0;
    width: var(--fillet);
    height: var(--fillet);
    pointer-events: none;
  }
  /* A quarter circle cut out of a square: the fill outside the curve, and the
     hairline on it, continuing the lip's side edge. */
  .lip::before {
    right: 100%;
    background:
      radial-gradient(circle at 0 100%, transparent calc(var(--fillet) - 1px), var(--edge) calc(var(--fillet) - 0.5px), transparent calc(var(--fillet) + 0.5px)),
      radial-gradient(circle at 0 100%, transparent calc(var(--fillet) - 0.5px), var(--fill) var(--fillet));
  }
  .lip::after {
    left: 100%;
    background:
      radial-gradient(circle at 100% 100%, transparent calc(var(--fillet) - 1px), var(--edge) calc(var(--fillet) - 0.5px), transparent calc(var(--fillet) + 0.5px)),
      radial-gradient(circle at 100% 100%, transparent calc(var(--fillet) - 0.5px), var(--fill) var(--fillet));
  }
  .keys {
    position: relative;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
  }
  /* One column wide, moved by the picked option's index. */
  .thumb {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: calc(100% / var(--n));
    border-radius: 999px;
    background: color-mix(in srgb, var(--tone) 22%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--tone) 42%, transparent);
    transform: translateX(calc(100% * var(--at)));
    transition:
      transform calc(var(--dur-view) * 1.5) var(--ease-enter),
      background var(--dur-view) var(--ease-enter),
      box-shadow var(--dur-view) var(--ease-enter);
  }
  button {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 5px 14px;
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 13px;
    font-weight: 500;
    white-space: nowrap;
    transition: color var(--dur-state) var(--ease-enter);
  }
  button:hover:not(.active) {
    color: var(--text);
  }
  button.active {
    color: var(--text);
    font-weight: 600;
  }
  button.active :global(svg) {
    color: var(--tone);
  }
  .lip[data-source-tone="all"] button.active :global(svg) {
    color: var(--text);
  }
  /* Windows contrast themes: the thumb is a background forcing would blank,
     so the chosen option takes the system selection colours. */
  @media (forced-colors: active) {
    .thumb {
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
