<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { GenreHit } from "../api";
  import { formatCount } from "../format";
  import { genreEnding, matchGenres } from "../genreMatch";
  import { t } from "../i18n.svelte";
  import Icon from "./Icon.svelte";
  import LipOutline from "./LipOutline.svelte";

  /// The filter field of Local's Tracks, Albums and Artists, with genres in it. A small field at
  /// rest; used, it widens once, and a lip comes out under it with the genres the text names (the
  /// largest ones before any text). A genre taken becomes a tag at the field's right end, so typing
  /// always starts at the left; every tag narrows the list further.
  ///
  /// The lit genre stands in lighter text in the field: that is what Tab adds. The arrows light
  /// another one, Enter keeps the words and closes the lip, Backspace in the empty field takes the
  /// last tag away. The small arrow opens every genre as a panel the lip slides out into.
  let {
    value,
    onText,
    tags,
    onTags,
    load,
    revision = 0,
    count = (genre) => genre.tracks,
    placeholder,
  }: {
    /// The words the page filters its rows by.
    value: string;
    onText: (text: string) => void;
    /// The genres the list is narrowed to.
    tags: readonly string[];
    onTags: (tags: string[]) => void;
    /// The genres of what has all of `within`.
    load: (within: readonly string[]) => Promise<GenreHit[]>;
    /// Another number asks for the genres again (the library changed).
    revision?: number;
    /// How many rows of this page a genre leaves; one that leaves none is not offered.
    count?: (genre: GenreHit) => number;
    placeholder: string;
  } = $props();

  /// More genres than this may not all show in the lip's row: it slides, says how many there are,
  /// and has the arrow that opens them all.
  const IN_ROW = 3;
  /// How long the closing lip keeps what it showed, a little over its slide (`--dur-view`).
  const CLOSE_MS = 280;

  const id = $props.id();
  let input = $state<HTMLInputElement | null>(null);
  let content = $state<HTMLElement | null>(null);
  let scroller = $state<HTMLElement | null>(null);
  let genres = $state.raw<GenreHit[]>([]);

  let focused = $state(false);
  /// Closed by Enter or Escape, until the next letter, a click or an arrow.
  let shut = $state(false);
  /// A genre is lit only once it was asked for, by a letter, an arrow or the panel: Tab only
  /// passes through a field it was not typed in.
  let asked = $state(false);
  let all = $state(false);
  let active = $state(0);
  let requests = 0;

  const typed = $derived(value.trim() !== "");
  const offers = $derived(genres.filter((genre) => !tags.includes(genre.name) && count(genre) > 0));
  const matches = $derived(
    typed ? matchGenres(offers, value, count) : [...offers].sort((a, b) => count(b) - count(a)),
  );
  const open = $derived(focused && !shut && offers.length > 0);
  const many = $derived(matches.length > IN_ROW);
  const panel = $derived(open && many && all);
  const at = $derived(Math.min(active, Math.max(0, matches.length - 1)));
  const lit = $derived(open && asked ? matches[at] : undefined);
  /// The lit genre in the field, after the text: the rest of its name where the text starts it, or
  /// all of it (after an arrow) where the text is a word further in.
  const starts = $derived(lit !== undefined && lit.name.toLowerCase().startsWith(value.toLowerCase()));
  const ending = $derived(!lit ? "" : !typed ? lit.name : starts ? genreEnding(lit.name, value) : lit.name);

  $effect(() => {
    const within = [...tags];
    void revision;
    untrack(() => {
      requests += 1;
      const mine = requests;
      load(within).then(
        (hits) => {
          if (mine === requests) genres = hits;
        },
        () => {},
      );
    });
  });

  /// The lip's size, which its own content sets (as Explore's keys set its lip's), never the
  /// window: a row that goes on, and the panel, take their width from the field in CSS.
  let width = $state(0);
  let height = $state(0);

  /// What the lip draws: what it offers now, or what it showed last while it slides back in.
  let drawn = $state.raw<{ matches: GenreHit[]; panel: boolean; many: boolean } | null>(null);
  $effect.pre(() => {
    if (open) {
      drawn = { matches, panel, many };
      return;
    }
    const timer = setTimeout(() => {
      drawn = null;
      width = 0;
      height = 0;
    }, CLOSE_MS);
    return () => clearTimeout(timer);
  });

  $effect(() => {
    const node = content;
    if (!node || !open) return;
    void drawn;
    const measure = () => {
      width = node.offsetWidth;
      height = node.offsetHeight;
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  });

  /// The row or the panel goes on past an edge.
  let before = $state(false);
  let after = $state(false);
  function edges() {
    const node = scroller;
    if (!node) return;
    const [from, seen, size] = panel
      ? [node.scrollTop, node.clientHeight, node.scrollHeight]
      : [node.scrollLeft, node.clientWidth, node.scrollWidth];
    before = from > 2;
    after = from + seen < size - 2;
  }
  // Other genres start at the row's left end, or the panel's top, again.
  $effect(() => {
    void drawn;
    if (!scroller) return;
    scroller.scrollLeft = 0;
    scroller.scrollTop = 0;
  });
  $effect(() => {
    void [drawn, width, height];
    if (scroller) untrack(edges);
  });

  function onInput(text: string) {
    shut = false;
    active = 0;
    asked = all || text.trim() !== "";
    onText(text);
  }

  function clear() {
    onInput("");
    input?.focus();
  }

  function add(genre: string) {
    active = 0;
    asked = all;
    onText("");
    onTags([...tags, genre]);
    input?.focus();
  }

  function remove(genre: string) {
    onTags(tags.filter((tag) => tag !== genre));
    input?.focus();
  }

  function close() {
    shut = true;
    all = false;
    asked = false;
    active = 0;
  }

  function toggleAll() {
    all = !all;
    asked = all || typed;
    active = 0;
    input?.focus();
  }

  /// Lights another genre and slides it into view. The first press lights the first one.
  async function move(by: number, round: boolean) {
    const to = asked ? at + by : 0;
    asked = true;
    if (round) active = (to + matches.length) % matches.length;
    else if (to >= 0 && to < matches.length) active = to;
    await tick();
    const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    document
      .getElementById(`${id}-${at}`)
      ?.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: still ? "auto" : "smooth" });
  }

  /// How many genres stand side by side in the panel.
  const columns = () => (scroller ? getComputedStyle(scroller).gridTemplateColumns.split(" ").length : 1);
  const caretAtEnd = () => input !== null && input.selectionStart === input.value.length;

  function onKeydown(event: KeyboardEvent) {
    // A key that picks letters in an input method is not ours, nor is one with a modifier.
    if (event.isComposing || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
    const { key } = event;
    const vertical = key === "ArrowDown" || key === "ArrowUp";
    if (key === "Backspace" && value === "" && tags.length > 0) onTags(tags.slice(0, -1));
    else if (vertical && shut) shut = false;
    else if (!open) return;
    else if (key === "Enter") close();
    else if (key === "Escape") {
      event.stopPropagation();
      close();
    } else if (matches.length === 0) return;
    else if (vertical && panel) void move(key === "ArrowDown" ? columns() : -columns(), false);
    else if (vertical) void move(key === "ArrowDown" ? 1 : -1, true);
    else if (key === "ArrowRight" && caretAtEnd()) void move(1, true);
    // Back along the row; at its first genre the caret moves into the text.
    else if (key === "ArrowLeft" && caretAtEnd() && asked && at > 0) void move(-1, true);
    else if (key === "Tab" && lit) add(lit.name);
    else return;
    event.preventDefault();
  }

  /// The tags keep to one line: the last one is in view, the ones before it a scroll away.
  let strip = $state<HTMLElement | null>(null);
  let earlier = $state(false);
  $effect(() => {
    // The clear button, the count and the widening field take from its room too.
    void [tags, value !== "", open, many, width];
    if (strip) strip.scrollLeft = strip.scrollWidth;
  });
</script>

<!-- A press anywhere in it but on the text keeps the focus in the text. -->
<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div
  class="genre-filter"
  class:used={value !== "" || tags.length > 0}
  class:open
  class:flat={panel}
  data-source-tone="local"
  style:--lip-w={many || width === 0 ? undefined : `${width}px`}
  style:--lip-h={height === 0 ? undefined : `${height}px`}
  onmousedown={(event) => event.target !== input && event.preventDefault()}
  onclick={(event) => (event.target as Element).closest("button, input, .lip") === null && input?.focus()}
>
  <div class="glow" aria-hidden="true"></div>
  <LipOutline />
  <div class="field">
    <span class="mark" aria-hidden="true"><Icon name="hard-drive" size={16} /></span>
    <div class="text">
      {#if ending !== ""}
        <span class="ending" aria-hidden="true"
          ><span class="typed">{typed ? value : ""}</span>{#if typed && !starts}<span class="to"><Icon name="arrow-right" size={12} /></span>{/if}{ending}</span
        >
      {/if}
      <input
        bind:this={input}
        type="text"
        placeholder={ending !== "" ? "" : placeholder}
        aria-label={placeholder}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={`${id}-list`}
        aria-activedescendant={lit ? `${id}-${at}` : undefined}
        autocomplete="off"
        spellcheck="false"
        data-perf-filter
        {value}
        oninput={(event) => onInput(event.currentTarget.value)}
        onclick={() => (shut = false)}
        onkeydown={onKeydown}
        onfocus={() => {
          focused = true;
          shut = false;
        }}
        onblur={() => {
          focused = false;
          close();
        }}
      />
    </div>
    {#if value !== ""}
      <button type="button" class="clear" onclick={clear} aria-label={t("filter.clear")}><Icon name="x" size={14} /></button>
    {/if}
    {#if open}
      <!-- For the eye and the mouse: a screen reader counts the options itself. -->
      <span class="more" aria-hidden="true">
        {#if many && !panel}<span class="tnum">{lit ? `${at + 1}/` : ""}{matches.length}</span>{/if}
        <button type="button" tabindex="-1" class="all" class:idle={!many} onclick={toggleAll}><Icon name="chevron-down" size={15} /></button>
      </span>
    {/if}
    {#if tags.length > 0}
      <ul class="tags" class:earlier bind:this={strip} onscroll={() => (earlier = (strip?.scrollLeft ?? 0) > 2)}>
        {#each tags as tag (tag)}
          <li>
            <span class="name">{tag}</span>
            <button type="button" onclick={() => remove(tag)} aria-label={t("filter.removeGenre", { genre: tag })}><Icon name="x" size={12} /></button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {#if drawn}
    <div class="lip" class:row={!drawn.panel} class:many={drawn.many} bind:this={content} aria-hidden={!open}>
      {#if drawn.matches.length === 0}
        <p>{t("filter.noGenre")}</p>
      {:else}
        {#key drawn.panel}
          <div
            bind:this={scroller}
            id={`${id}-list`}
            class={drawn.panel ? "grid" : "offers"}
            class:before
            class:after
            role="listbox"
            aria-orientation={drawn.panel ? undefined : "horizontal"}
            aria-label={t("tagEditor.field.genres")}
            onscroll={edges}
          >
            {#each drawn.matches as genre, index (genre.name)}
              {@const on = lit !== undefined && index === at}
              <!-- svelte-ignore a11y_click_events_have_key_events -->
              <div
                id={`${id}-${index}`}
                class="offer"
                class:active={on}
                role="option"
                tabindex="-1"
                aria-selected={on}
                title={genre.name}
                onclick={() => add(genre.name)}
              >
                <span class="name">{genre.name}</span>
                <span class="count tnum">{formatCount(count(genre))}</span>
                {#if on && !drawn.panel}<kbd>Tab</kbd>{/if}
              </div>
            {/each}
          </div>
        {/key}
      {/if}
    </div>
  {/if}
</div>

<style>
  /* The page's header lays it out (app.css `.page-head.with-lip`). The lip hangs into the header's
     own space under it: the list moves only for what does not fit there. */
  .genre-filter {
    --H: 38px;
    --d: 1px;
    /* What the lip leaves the field at each side: its round corner and the fillet. */
    --lip-x: 19px;
    --lip-w: calc(100% - 2 * var(--lip-x));
    --lip-h: 39px;
    /* The header's margin under it, and what stays free between the lip and the list. */
    --below: 24px;
    --clear: 7px;
    --fill: var(--well-deep);
    --edge: var(--line);
    /* What glides (app.css registers these); the outline and the height read them. */
    --offer-w: var(--lip-w);
    --offer-h: var(--lip-h);
    position: relative;
    z-index: 20;
    isolation: isolate;
    flex: 1 1 230px;
    min-width: 0;
    max-width: 230px;
    height: calc(var(--H) + var(--offer-open) * max(0px, var(--offer-h) + var(--clear) - var(--below)));
    cursor: text;
    transition:
      max-width var(--dur-view) var(--ease-enter) calc(var(--dur-state) / 2),
      --offer-open var(--dur-view) var(--ease-enter),
      --offer-flat var(--dur-view) var(--ease-enter),
      --offer-w var(--dur-view) var(--ease-enter),
      --offer-h var(--dur-view) var(--ease-enter);
  }
  .genre-filter.used,
  .genre-filter.open,
  .genre-filter:focus-within {
    max-width: 420px;
  }
  .genre-filter.open {
    --offer-open: 1;
  }
  /* Opening, the field starts at once and the lip follows; closing, the other way round. */
  .genre-filter:is(.open, :focus-within) {
    transition:
      max-width var(--dur-view) var(--ease-enter),
      --offer-open var(--dur-view) var(--ease-enter) calc(var(--dur-state) / 2),
      --offer-flat var(--dur-view) var(--ease-enter),
      --offer-w var(--dur-view) var(--ease-enter),
      --offer-h var(--dur-view) var(--ease-enter);
  }
  .genre-filter.flat {
    --offer-flat: 1;
  }
  /* In a narrow window the page's other tools take the line under it, 10px away. */
  @container (max-width: 720px) {
    .genre-filter {
      --below: 10px;
    }
  }
  .genre-filter:hover {
    --fill: linear-gradient(var(--surface-1), var(--surface-1)), var(--well-deep);
  }
  /* The outline is the focus ring, in the source's colour, as Explore's search has it. */
  .genre-filter:has(input:focus) {
    --d: 1.5px;
    --fill: var(--well-deep);
    --edge: color-mix(in srgb, var(--tone) 70%, transparent);
  }
  .glow {
    position: absolute;
    z-index: -1;
    inset: -8px -8px auto;
    height: calc(var(--H) + var(--offer-open) * var(--offer-h) + 16px);
    border-radius: 26px;
    background: color-mix(in srgb, var(--tone) 32%, transparent);
    filter: blur(22px);
    opacity: 0;
    pointer-events: none;
    transition: opacity calc(var(--dur-view) * 2) var(--ease-enter);
  }
  .open .glow {
    opacity: 0.6;
  }
  /* Behind the whole panel the same light would tint it. */
  .flat .glow {
    opacity: 0.35;
  }

  .field {
    position: relative;
    display: flex;
    align-items: center;
    gap: 7px;
    height: var(--H);
    padding: 0 6px 0 12px;
  }
  /* A plain field at rest: the library's mark comes in as it is used. */
  .mark {
    display: grid;
    flex: none;
    place-items: center;
    width: 0;
    margin-right: -7px;
    overflow: hidden;
    color: var(--tone);
    opacity: 0;
    transition:
      width var(--dur-view) var(--ease-enter),
      margin var(--dur-view) var(--ease-enter),
      opacity var(--dur-state) var(--ease-enter);
  }
  :is(.used, .open, .genre-filter:focus-within) .mark {
    width: 17px;
    margin-right: 2px;
    opacity: 1;
  }
  .text {
    position: relative;
    flex: 1 1 90px;
    min-width: 70px;
    height: 28px;
    overflow: hidden;
  }
  /* The outline draws the well and the ring. */
  .text input {
    position: relative;
    width: 100%;
    height: 28px;
    padding: 0;
    border: 0;
    outline: none;
    background: none;
    box-shadow: none;
    color: var(--text);
    font: inherit;
  }
  .text input::placeholder {
    color: var(--text-muted);
  }
  .text input:placeholder-shown {
    text-overflow: ellipsis;
  }
  .ending {
    position: absolute;
    inset: 0;
    color: var(--text-muted);
    line-height: 28px;
    white-space: pre;
    pointer-events: none;
  }
  .typed {
    visibility: hidden;
  }
  .to {
    display: inline-block;
    margin: 0 6px;
    opacity: 0.7;
    vertical-align: -1px;
  }
  .clear,
  .all,
  .tags button {
    display: grid;
    flex: none;
    place-items: center;
    color: var(--text-muted);
  }
  .clear {
    width: 24px;
    height: 24px;
    border-radius: 6px;
  }
  .clear:hover,
  .all:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  /* Always at the right end, whatever is typed, and never so many that the text has no place. */
  .tags {
    display: flex;
    flex: 0 1 auto;
    gap: 5px;
    min-width: 0;
    max-width: 62%;
    margin: 0;
    padding: 0;
    overflow-x: auto;
    border-radius: 7px;
    list-style: none;
    scrollbar-width: none;
  }
  .tags.earlier {
    mask-image: linear-gradient(to right, transparent, #000 22px);
  }
  .tags li {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    height: 28px;
    padding: 0 4px 0 10px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 17%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
    font-size: 13px;
    font-weight: 600;
  }
  .tags button {
    width: 20px;
    height: 20px;
    border-radius: 5px;
  }
  .tags button:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  .name {
    max-width: 150px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .more {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 2px;
    color: var(--text-muted);
    font-size: 11.5px;
  }
  .all {
    width: 24px;
    height: 26px;
    border-radius: 7px;
  }
  /* Its place is kept, so nothing beside it moves as letters come and go. */
  .all.idle {
    visibility: hidden;
  }
  .all :global(svg) {
    transition: transform var(--dur-state) var(--ease-enter);
  }
  .flat .all :global(svg) {
    transform: rotate(180deg);
  }

  /* In the outline's lip: one row, or every genre in columns. */
  .lip {
    position: absolute;
    top: var(--H);
    left: 50%;
    width: 100%;
    padding: 1px 8px 9px;
    /* Never past the outline while that is on its way. */
    clip-path: inset(0 0 max(0px, 100% - var(--offer-open) * var(--offer-h)) 0);
    opacity: 0;
    pointer-events: none;
    transform: translate(-50%, -7px);
    animation: lip-in var(--dur-state) var(--ease-enter) calc(var(--dur-state) / 2) backwards;
    transition:
      opacity var(--dur-micro) var(--ease-enter),
      transform var(--dur-view) var(--ease-enter);
  }
  @keyframes lip-in {
    from {
      opacity: 0;
      transform: translate(-50%, -7px);
    }
  }
  .lip.row {
    width: max-content;
    max-width: calc(100% - 2 * var(--lip-x));
    padding: 3px 12px 10px;
  }
  .lip.row.many {
    width: calc(100% - 2 * var(--lip-x));
  }
  .open .lip {
    opacity: 1;
    pointer-events: auto;
    transform: translateX(-50%);
    transition:
      opacity var(--dur-state) var(--ease-enter) var(--dur-state),
      transform var(--dur-view) var(--ease-enter) calc(var(--dur-state) / 2);
  }
  .lip p {
    margin: 0;
    color: var(--text-muted);
    font-size: 12.5px;
    line-height: 26px;
  }
  .offers,
  .grid {
    --fade: 22px;
    overscroll-behavior: contain;
    scrollbar-width: none;
  }
  .offers {
    display: flex;
    gap: 6px;
    overflow-x: auto;
    scroll-padding-inline: var(--fade);
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(126px, 1fr));
    gap: 2px;
    max-height: 208px;
    overflow-y: auto;
    scroll-padding-block: var(--fade);
    animation: genres-in var(--dur-view) var(--ease-enter) calc(var(--dur-state) / 2) backwards;
  }
  @keyframes genres-in {
    from {
      opacity: 0;
      transform: translateY(-4px);
    }
  }
  /* An edge it goes past fades, instead of a scroll bar. */
  .offers.after {
    mask-image: linear-gradient(to right, #000 calc(100% - var(--fade)), transparent);
  }
  .offers.before {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade));
  }
  .offers.before.after {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade), #000 calc(100% - var(--fade)), transparent);
  }
  .grid.after {
    mask-image: linear-gradient(#000 calc(100% - var(--fade)), transparent);
  }
  .grid.before {
    mask-image: linear-gradient(transparent, #000 var(--fade));
  }
  .grid.before.after {
    mask-image: linear-gradient(transparent, #000 var(--fade), #000 calc(100% - var(--fade)), transparent);
  }

  .offer {
    display: flex;
    align-items: center;
    cursor: pointer;
  }
  .count {
    flex: none;
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 500;
  }
  /* Dashed is an offer, solid is a tag. */
  .offers .offer {
    flex: none;
    gap: 6px;
    height: 26px;
    padding: 0 8px;
    border: 1px dashed color-mix(in srgb, var(--accent) 45%, transparent);
    border-radius: 7px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
  }
  .offers .offer:hover,
  .offers .offer.active {
    border-color: var(--accent);
    color: var(--text);
  }
  kbd {
    padding: 0 5px;
    border-radius: 4px;
    background: var(--accent);
    color: var(--on-accent);
    font: 700 10.5px/16px var(--font-ui);
  }
  .grid .offer {
    justify-content: space-between;
    gap: 5px;
    min-width: 0;
    height: 28px;
    padding: 0 7px;
    border-radius: 7px;
    color: color-mix(in srgb, var(--text) 90%, transparent);
    font-size: 12px;
    font-weight: 550;
    letter-spacing: -0.01em;
  }
  .grid .name {
    max-width: none;
    min-width: 0;
  }
  .grid .offer:hover {
    background: var(--surface-2);
  }
  .grid .offer.active {
    background: color-mix(in srgb, var(--accent) 17%, transparent);
    color: var(--text);
  }

  @media (prefers-reduced-motion: reduce) {
    .genre-filter,
    .genre-filter:is(.open, :focus-within),
    .mark,
    .lip,
    .open .lip {
      transition: none;
    }
    .lip,
    .grid {
      animation: none;
    }
  }
  @media (forced-colors: active) {
    .tags li {
      border: 1px solid ButtonText;
    }
    .offers .offer.active {
      border: 1px solid Highlight;
    }
    .grid .offer.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
