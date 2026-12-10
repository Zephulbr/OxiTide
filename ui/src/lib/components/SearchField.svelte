<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import Loading from "./Loading.svelte";
  import { searchHistory } from "../searchHistory.svelte";
  import type { RecentOffer } from "../recentOffer.svelte";
  import { t } from "../i18n.svelte";

  /// The catalog search field with its recent-searches dropdown, shared by
  /// Explore (a live search) and Home (a launcher that opens Explore). It
  /// records a query in the recent searches when it is submitted (Enter, or a
  /// recent search picked) and then hands it to `onsearch`. The input keeps
  /// the `search-input` id, which `focusSearch` (Ctrl+F, /) looks up; only
  /// one page is mounted at a time. A typed query can be cleared with the ×
  /// button or Esc (once the recent searches are closed).
  let {
    value,
    oninput,
    onsearch,
    busy = false,
    compact = false,
    placeholder,
    icon = "search",
    tone,
    end,
    frame = true,
    offer,
  }: {
    value: string;
    oninput: (value: string) => void;
    onsearch: (query: string) => void;
    /// A search is running over results already on screen.
    busy?: boolean;
    /// The field's hint and name; TIDAL's search by default. Explore names
    /// every source when another one can search (V2 M4 T32).
    placeholder?: string;
    /// Home's smaller field; Explore's is the page's hero.
    compact?: boolean;
    /// The glyph at the field's start: the search scope's source mark on
    /// Explore and Home, popping in when it changes.
    icon?: IconName;
    /// A source's colour for that glyph (`data-source-tone`); muted without one.
    tone?: string;
    /// Controls inside the field's end, after the × (Home's scope switch). The
    /// field is then drawn as a box around a bare input, so they never cover
    /// the text.
    end?: Snippet;
    /// False when the page draws the field's outline and fill itself (Explore,
    /// whose field and scope lip are one outline): the input is then clear.
    frame?: boolean;
    /// The page lists the recent searches itself (Explore's pocket): the field
    /// keeps this current and draws no dropdown.
    offer?: RecentOffer;
  } = $props();

  let input: HTMLInputElement | undefined = $state();

  const history = searchHistory();

  let focused = $state(false);
  let dismissed = $state(false);
  let active = $state(-1);

  /// The recent searches that match what is typed; with an offer, every recent
  /// search with those first, so the page's list never stands empty while there
  /// are any (owner smoke, 2026-12-08).
  const suggestions = $derived.by(() => {
    const hits = history.matches(value);
    if (!offer) return hits;
    return [...hits, ...history.entries.filter((entry) => !hits.includes(entry))];
  });
  const showSuggestions = $derived(focused && !dismissed && suggestions.length > 0);
  /// Whether the list is open: with an offer, for as long as the field has focus
  /// (the page's pocket stays steady while matches come and go as one types);
  /// the dropdown only while something matches.
  const listOpen = $derived(offer ? focused && !dismissed : showSuggestions);

  function onInput(next: string) {
    dismissed = false;
    active = -1;
    oninput(next);
  }

  function submit(query: string) {
    history.record(query);
    dismissed = true;
    active = -1;
    onsearch(query);
  }

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" && suggestions.length > 0) {
      event.preventDefault();
      dismissed = false;
      active = active < suggestions.length - 1 ? active + 1 : 0;
    } else if (event.key === "ArrowUp" && suggestions.length > 0) {
      event.preventDefault();
      dismissed = false;
      active = active > 0 ? active - 1 : suggestions.length - 1;
    } else if (event.key === "Enter") {
      if (showSuggestions && active >= 0) {
        event.preventDefault();
        submit(suggestions[active]);
      } else {
        submit(value);
      }
    } else if (event.key === "Escape" && listOpen) {
      event.preventDefault();
      dismissed = true;
      active = -1;
    } else if (event.key === "Escape" && value) {
      // Clears the query before Esc means anything to the app (closing Now
      // Playing, the queue).
      event.preventDefault();
      event.stopPropagation();
      onInput("");
    }
  }

  function clear() {
    onInput("");
    input?.focus();
  }

  function clearHistory() {
    history.clear();
    active = -1;
  }

  $effect.pre(() => {
    if (!offer) return;
    offer.open = listOpen;
    offer.items = suggestions;
    offer.active = active;
  });
  $effect.pre(() => {
    if (!offer) return;
    offer.pick = submit;
    offer.clear = clearHistory;
    offer.hover = (index) => (active = index);
  });
</script>

<div class="search-bar" class:compact class:framed={!!end} data-source-tone={tone}>
  <span class="search-icon" aria-hidden="true">
    {#key icon}<span class="glyph"><Icon name={icon} size={16} /></span>{/key}
  </span>
  <!-- With controls at the end, the box is the field (the shared recipe) and
       the input inside it is bare. -->
  <span class="box" class:search-input={!!end}>
  <input
    bind:this={input}
    id="search-input"
    name="oxitide-search"
    class={end ? "bare" : frame ? "search-input search-bar-input" : "search-bar-input unframed"}
    {value}
    oninput={(event) => onInput(event.currentTarget.value)}
    onkeydown={onKeydown}
    onfocus={() => {
      focused = true;
      dismissed = false;
    }}
    onclick={() => {
      // A click on the field it already has reopens the list Esc closed.
      dismissed = false;
    }}
    onblur={() => {
      focused = false;
      active = -1;
    }}
    placeholder={placeholder ?? t("search.placeholder")}
    aria-label={placeholder ?? t("search.placeholder")}
    autocomplete="off"
    spellcheck="false"
    role="combobox"
    aria-autocomplete="list"
    aria-expanded={showSuggestions}
    aria-controls="search-suggestions"
    aria-activedescendant={showSuggestions && active >= 0 ? `search-suggestion-${active}` : undefined}
  />
  {#if value}
    <button
      type="button"
      class="clear"
      aria-label={t("search.clear")}
      title={t("search.clear")}
      onmousedown={(event) => event.preventDefault()}
      onclick={clear}
    ><Icon name="x" size={15} /></button>
  {/if}
  {#if end}<span class="end">{@render end()}</span>{/if}
  </span>
  {#if busy}
    <Loading label={t("search.searching")} />
  {/if}
  {#if showSuggestions && !offer}
    <div class="suggest">
      <div class="suggest-head">
        <span>{t("search.recent")}</span>
        <button
          type="button"
          class="suggest-clear"
          aria-label={t("search.clearRecent")}
          title={t("search.clearRecent")}
          onmousedown={(event) => event.preventDefault()}
          onclick={clearHistory}
        ><Icon name="x" size={14} /></button>
      </div>
      <!-- The listbox wraps only the options; focus stays in the combobox. -->
      <div id="search-suggestions" role="listbox" aria-label={t("search.recent")}>
        {#each suggestions as suggestion, i (suggestion)}
          <button
            id={`search-suggestion-${i}`}
            type="button"
            role="option"
            tabindex="-1"
            aria-selected={i === active}
            class:active={i === active}
            onmouseenter={() => (active = i)}
            onmouseleave={() => (active = -1)}
            onmousedown={(event) => event.preventDefault()}
            onclick={() => submit(suggestion)}
          >
            <span class="suggest-icon"><Icon name="search" size={14} /></span>
            <span class="suggest-text">{suggestion}</span>
          </button>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .search-bar {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
  }
  /* The field and its clear button. */
  .box {
    position: relative;
    display: flex;
    align-items: center;
    flex: 1;
    min-width: 0;
  }
  .search-bar-input {
    flex: 1;
    min-width: 0;
    height: 48px;
    padding-left: 44px;
    padding-right: 42px;
    font-size: 15px;
    box-shadow: var(--shadow-panel);
  }
  /* The page draws the outline and fill; the border stays, clear, so the
     text sits where a framed field's does. */
  .unframed {
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background: none;
    color: var(--text);
    box-shadow: none;
  }
  .unframed::placeholder {
    color: var(--text-muted);
  }
  /* The page's outline shows the focus (Explore's takes the scope's colour). */
  .unframed:focus-visible {
    outline: none;
  }
  /* A scoped field's focus (Home's launcher): the outline takes the scope's
     colour, the muted text colour on All, and a wash of it bleeds inwards
     (app.css `--scope-bleed`; Explore's outline does the same). */
  .search-bar {
    --focus-tone: var(--text-muted);
  }
  .search-bar[data-source-tone] {
    --focus-tone: var(--tone);
  }
  .framed .box {
    transition:
      background var(--dur-state) var(--ease-enter),
      border-color var(--dur-state) var(--ease-enter),
      --scope-bleed var(--dur-state) var(--ease-enter);
  }
  .framed .box:focus-within {
    --scope-bleed: color-mix(in srgb, var(--focus-tone) 24%, transparent);
    border-color: color-mix(in srgb, var(--focus-tone) 70%, transparent);
    background: var(--surface-3);
    box-shadow:
      inset 0 0 10px var(--scope-bleed),
      var(--shadow-panel);
  }
  @media (forced-colors: active) {
    .unframed:focus-visible {
      outline: 2px solid Highlight;
    }
  }
  .search-icon {
    position: absolute;
    z-index: 1;
    left: 16px;
    display: grid;
    place-items: center;
    color: var(--search-icon-color, var(--text-muted));
    pointer-events: none;
    transition: color var(--dur-view) var(--ease-enter);
  }
  .glyph {
    display: grid;
    animation: glyph-in var(--dur-view) var(--ease-enter);
  }
  @keyframes glyph-in {
    from {
      opacity: 0;
      transform: scale(0.55) rotate(-25deg);
    }
  }
  /* Inside the field's end, so the spinner after the field keeps its place. */
  .clear {
    position: absolute;
    right: 10px;
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    color: var(--text-muted);
  }
  .clear:hover,
  .clear:focus-visible {
    background: var(--surface-3);
    color: var(--text);
  }
  .search-bar[data-source-tone] {
    --search-icon-color: var(--tone);
  }
  /* A field with controls at its end: the box is the field, sized like the
     input above; the input inside is bare and the controls follow it. */
  .framed .box {
    gap: 4px;
    height: 48px;
    padding: 0 5px 0 44px;
    font-size: 15px;
    box-shadow:
      inset 0 0 10px var(--scope-bleed),
      var(--shadow-panel);
  }
  .compact.framed .box {
    height: 40px;
    padding-left: 38px;
    font-size: 14px;
  }
  .bare {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: inherit;
    font: inherit;
    outline: none;
  }
  .bare::placeholder {
    color: var(--text-muted);
  }
  .framed .clear {
    position: static;
    flex: none;
  }
  .end {
    display: flex;
    align-items: center;
    flex: none;
  }
  /* Home's launcher: a step smaller, so the greeting stays the page's lead. */
  .compact .search-bar-input {
    height: 40px;
    padding-left: 38px;
    font-size: 14px;
  }
  .compact .search-icon {
    left: 13px;
  }
  /* Recent-search dropdown: the floating-overlay recipe (darker float veil +
     slight accent tint) shared with ContextMenu, so both stay legible over
     bright art and read as one overlay family. */
  .suggest {
    --suggest-fill: color-mix(in srgb, var(--accent) 8%, var(--surface-float));
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 10;
    min-width: 260px;
    max-width: 420px;
    padding: 4px;
    border: 1px solid transparent;
    border-radius: var(--radius-control);
    background:
      linear-gradient(var(--suggest-fill), var(--suggest-fill)) padding-box,
      var(--edge-lit) border-box;
    backdrop-filter: blur(var(--glass-blur));
    box-shadow: 0 6px 18px rgb(0 0 0 / 0.4);
  }
  .suggest-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 4px 4px 4px 10px;
    font-size: 12px;
    color: var(--text-muted);
  }
  .suggest-clear {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 50%;
    color: var(--text-muted);
  }
  .suggest-clear:hover {
    color: var(--text);
  }
  .suggest [role="option"] {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 10px;
    border-radius: 4px;
    text-align: left;
  }
  .suggest-icon {
    display: grid;
    place-items: center;
    flex: 0 0 auto;
    color: var(--text-muted);
  }
  .suggest [role="option"]:hover,
  .suggest [role="option"].active {
    background: var(--surface-2);
  }
  .suggest-text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
