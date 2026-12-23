<script lang="ts">
  import { formsMatch, searchForms, searchNeedle } from "../searchText";
  import Icon from "./Icon.svelte";

  let {
    value,
    options,
    label,
    search,
    onchange,
  }: {
    value: string;
    /// `note`: a muted word at the row's end (how many a filter would leave).
    options: { value: string; label: string; note?: string }[];
    label: string;
    /// A field over the options that narrows them, for a list too long to read through:
    /// its hint, and what it says when nothing matches.
    search?: { placeholder: string; none: string };
    onchange: (value: string) => void;
  } = $props();

  let open = $state(false);
  let active = $state(-1);
  let panel = $state<HTMLDivElement | null>(null);
  let button = $state<HTMLButtonElement | null>(null);
  let field = $state<HTMLInputElement | null>(null);
  let list = $state<HTMLElement | null>(null);
  let query = $state("");

  const id = $props.id();
  const needle = $derived(search ? searchNeedle(query) : "");
  /// What matches, the option of that very name first and those that start with it next: Enter
  /// takes the first.
  const shown = $derived.by(() => {
    if (needle === "") return options;
    const rank = (forms: string[]) => (forms.includes(needle) ? 0 : forms.some((form) => form.startsWith(needle)) ? 1 : 2);
    return options
      .map((option) => ({ option, forms: searchForms(option.label) }))
      .filter(({ forms }) => formsMatch(forms, needle))
      .sort((a, b) => rank(a.forms) - rank(b.forms))
      .map(({ option }) => option);
  });
  /// An id has no spaces, a value may.
  const optionId = (option: { value: string }) => `sort-option-${option.value.replace(/\s+/g, "_")}`;
  const activeId = $derived(active >= 0 && shown[active] ? optionId(shown[active]) : undefined);

  const current = $derived(options.find((option) => option.value === value)?.label ?? "");

  function close(refocus = true) {
    open = false;
    active = -1;
    if (refocus) button?.focus();
  }

  function toggle() {
    if (open) {
      close();
      return;
    }
    query = "";
    active = options.findIndex((option) => option.value === value);
    open = true;
  }

  function choose(option: { value: string; label: string }) {
    onchange(option.value);
    close();
  }

  function move(delta: -1 | 1) {
    if (shown.length === 0) return;
    active = (active + delta + shown.length) % shown.length;
    if (search) reveal();
  }

  /// Keeps the option the keys are on in view, in a list that scrolls.
  function reveal() {
    const id = activeId;
    if (id) document.getElementById(id)?.scrollIntoView?.({ block: "nearest" });
  }

  function onQuery(text: string) {
    query = text;
    active = searchNeedle(text) === "" ? -1 : 0;
  }

  function onKeydown(event: KeyboardEvent) {
    if (!open) {
      if (event.key === "ArrowDown" || event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        toggle();
      }
      return;
    }
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      move(event.key === "ArrowDown" ? 1 : -1);
    } else if ((event.key === "Home" || event.key === "End") && !search) {
      event.preventDefault();
      if (shown.length > 0) active = event.key === "Home" ? 0 : shown.length - 1;
    } else if (event.key === "Enter") {
      event.preventDefault();
      const option = shown[active];
      if (option) choose(option);
    } else if (event.key === "Escape") {
      event.preventDefault();
      close();
    } else if (event.key === "Tab") {
      // Refocus the trigger; the default Tab action then continues from it.
      close();
    }
  }

  // Focus the list (or its field) so arrows/Enter/Escape stay inside the dropdown.
  $effect(() => {
    if (open) (search ? field : list)?.focus();
  });

  function onWindowMouseDown(event: MouseEvent) {
    if (!open) return;
    if (panel && event.target instanceof Node && panel.contains(event.target)) return;
    if (button && event.target instanceof Node && button.contains(event.target)) return;
    close(false);
  }
</script>

<svelte:window onmousedown={onWindowMouseDown} />

<div class="select-wrap">
  <button
    bind:this={button}
    type="button"
    class="search-input select"
    aria-haspopup="listbox"
    aria-expanded={open}
    aria-label={label}
    onclick={toggle}
    onkeydown={onKeydown}
  >
    <span class="value">{current}</span>
    <span class="chevron" aria-hidden="true"><Icon name="chevron-down" size={14} /></span>
  </button>
  {#if open}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div bind:this={panel} class="panel list-glass" class:searching={search !== undefined} onkeydown={onKeydown}>
      {#if search}
        <input
          bind:this={field}
          class="search-input find"
          placeholder={search.placeholder}
          aria-label={search.placeholder}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded="true"
          aria-controls={`${id}-list`}
          aria-activedescendant={activeId}
          autocomplete="off"
          spellcheck="false"
          value={query}
          oninput={(event) => onQuery(event.currentTarget.value)}
        />
      {/if}
      <div
        bind:this={list}
        id={`${id}-list`}
        class="options"
        role="listbox"
        tabindex="-1"
        aria-label={label}
        aria-activedescendant={search ? undefined : activeId}
      >
        {#each shown as option, i (option.value)}
          <button
            id={optionId(option)}
            type="button"
            role="option"
            tabindex="-1"
            aria-selected={option.value === value}
            class:active={active === i}
            class:selected={option.value === value}
            onmouseenter={() => (active = i)}
            onmouseleave={() => (active = -1)}
            onclick={() => choose(option)}
          >
            <span class="label">{option.label}</span>
            {#if option.value === value}<Icon name="check" size={14} />{:else if option.note}<span class="note tnum">{option.note}</span>{/if}
          </button>
        {/each}
        {#if shown.length === 0 && search}<p class="none">{search.none}</p>{/if}
      </div>
    </div>
  {/if}
</div>

<style>
  .select-wrap {
    position: relative;
    display: flex;
    flex: 0 0 auto;
  }
  .select {
    display: flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
  }
  .chevron {
    display: grid;
    place-items: center;
    color: var(--text-muted);
  }
  /* The glass is app.css's `.list-glass` (shared with settings `Select`); this places it. */
  .panel {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    z-index: 50;
    display: flex;
    flex-direction: column;
    min-width: 100%;
    outline: none;
  }
  .options {
    display: flex;
    flex-direction: column;
    outline: none;
  }
  /* With a field over them the options scroll under it. */
  .searching {
    min-width: 240px;
  }
  .searching .options {
    max-height: min(380px, 52vh);
    overflow-y: auto;
  }
  .find {
    margin-bottom: 6px;
    padding: 7px 10px;
  }
  .note,
  .none {
    color: var(--text-muted);
    font-size: 12px;
  }
  .none {
    margin: 0;
    padding: 6px 10px;
  }
  .panel button {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 6px 10px;
    border-radius: 6px;
    text-align: left;
    white-space: nowrap;
  }
  .panel button :global(svg) {
    flex: 0 0 auto;
    color: var(--accent);
  }
  .panel button.active:not(.selected) {
    background: var(--surface-2);
  }
  /* The chosen option sits on the choice control's plate (Segmented, §2.18). */
  .panel button.selected {
    border-radius: 6px;
    background:
      linear-gradient(color-mix(in srgb, var(--accent) 16%, transparent), color-mix(in srgb, var(--accent) 16%, transparent)),
      var(--surface-raised);
    box-shadow: var(--shadow-raised);
    font-weight: 600;
  }
  /* Windows contrast themes (A-3): as Select. */
  @media (forced-colors: active) {
    .panel button.selected {
      forced-color-adjust: none;
      background: Highlight;
      color: HighlightText;
    }
    .panel button.active:not(.selected) {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
