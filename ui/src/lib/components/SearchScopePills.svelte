<script lang="ts">
  import Icon from "./Icon.svelte";
  import type { ScopeOption } from "../searchScope.svelte";

  /// Home's search scope (UP-D1), inside the launcher field's end: each option
  /// is its icon, and only the picked one opens its name, on a pill in its
  /// source's colour. Small, so the field keeps its room in a narrow window; the
  /// others name themselves in their tooltip and accessible name. Arrow keys move
  /// focus between options and never reach the global transport shortcuts.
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

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="pills" role="group" aria-label={label} onkeydown={onKeydown}>
  {#each options as option (option.value)}
    <button
      type="button"
      data-source-tone={option.tone}
      class:active={option.value === value}
      aria-pressed={option.value === value}
      title={option.label}
      onmousedown={(event) => event.preventDefault()}
      onclick={() => onchange(option.value)}
    >
      <Icon name={option.icon} size={14} />
      <span class="name">{option.label}</span>
    </button>
  {/each}
</div>

<style>
  /* A recess in the field's fill. */
  .pills {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--bg) 40%, transparent);
  }
  button {
    --plate-wash: color-mix(in srgb, var(--tone) 22%, transparent);
    display: inline-flex;
    align-items: center;
    height: 26px;
    padding: 0 8px;
    border-radius: 999px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    transition:
      background var(--dur-view) var(--ease-enter),
      box-shadow var(--dur-view) var(--ease-enter),
      color var(--dur-state) var(--ease-enter);
  }
  button[data-source-tone="all"] {
    --plate-wash: transparent;
  }
  button:hover:not(.active) {
    color: var(--text);
  }
  /* The picked one sits on the choice control's raised plate (DESIGN §2.19;
     2026-12-18, owner: it had a flat fill), washed with its source's colour,
     plain on All; the wash is an inset shadow so it fades with the shadows. */
  button.active {
    background: var(--surface-raised);
    box-shadow:
      var(--shadow-raised),
      inset 0 0 0 999px var(--plate-wash);
    color: var(--text);
  }
  button.active :global(svg) {
    color: var(--tone);
  }
  button.active[data-source-tone="all"] :global(svg) {
    color: var(--text);
  }
  /* The name opens on the picked option only: in the DOM for every option (its
     accessible name), drawn at zero width for the others. */
  .name {
    max-width: 0;
    overflow: hidden;
    opacity: 0;
    text-overflow: ellipsis;
    transition:
      max-width calc(var(--dur-view) * 1.5) var(--ease-enter),
      margin calc(var(--dur-view) * 1.5) var(--ease-enter),
      opacity var(--dur-view) var(--ease-enter);
  }
  .active .name {
    max-width: 80px;
    margin-left: 6px;
    opacity: 1;
  }
  @media (forced-colors: active) {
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
