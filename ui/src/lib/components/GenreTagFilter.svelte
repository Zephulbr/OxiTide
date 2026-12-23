<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { GenreHit } from "../api";
  import { formatCount } from "../format";
  import { genreEnding, matchGenres } from "../genreMatch";
  import { t } from "../i18n.svelte";
  import type { TrackView } from "../trackView.svelte";
  import Icon from "./Icon.svelte";
  import Loading from "./Loading.svelte";

  /// The track filter with genres in it, all on one line: the words typed filter the list as
  /// anywhere else, the genres they name are offered beside them (dashed), and a genre taken
  /// becomes a tag at the field's right end (solid), so typing always starts at the left; every
  /// tag narrows the list further. Nothing opens over the list. Tab takes the lit genre, the
  /// arrows light the next one, Enter keeps the words and puts the genres away, Backspace in the
  /// empty field takes the last tag away.
  let {
    view,
    tags,
    load,
    onTags,
  }: {
    view: TrackView;
    /// The genres the list is narrowed to.
    tags: readonly string[];
    /// The genres of the tracks that have all of `within`.
    load: (within: readonly string[]) => Promise<GenreHit[]>;
    onTags: (tags: string[]) => void;
  } = $props();

  /// About as many genres as the field shows at once: more get a counter.
  const IN_VIEW = 3;

  const id = $props.id();
  let input = $state<HTMLInputElement | null>(null);
  let row = $state<HTMLElement | null>(null);
  let genres = $state.raw<GenreHit[]>([]);
  /// Put away after a pick, by Enter, by Escape and without the focus, until the next letter, a
  /// click or an up or down arrow: Tab only passes through a field it was not typed in.
  let open = $state(false);
  let active = $state(0);
  /// The row goes on past its left or right edge.
  let before = $state(false);
  let after = $state(false);
  let asked = 0;

  const offered = $derived(open ? matchGenres(genres, view.filter) : []);
  const at = $derived(Math.min(active, Math.max(0, offered.length - 1)));
  /// The rest of the lit genre's name, in grey after the text it starts with.
  const ending = $derived(offered.length > 0 ? genreEnding(offered[at].name, view.filter) : "");

  $effect(() => {
    const within = [...tags];
    untrack(() => {
      asked += 1;
      const mine = asked;
      load(within).then(
        (hits) => {
          if (mine === asked) genres = hits;
        },
        () => {},
      );
    });
  });

  // Other genres start at the row's left end again.
  $effect(() => {
    void offered;
    if (!row) return;
    row.scrollLeft = 0;
    untrack(edges);
  });

  function edges() {
    if (!row) return;
    before = row.scrollLeft > 2;
    after = row.scrollLeft + row.clientWidth < row.scrollWidth - 2;
  }

  function show() {
    if (open) return;
    open = true;
    active = 0;
  }

  function onInput(text: string) {
    open = true;
    active = 0;
    view.setFilter(text);
  }

  function add(genre: string) {
    open = false;
    active = 0;
    view.setFilter("");
    onTags([...tags, genre]);
    input?.focus();
  }

  function remove(genre: string) {
    onTags(tags.filter((tag) => tag !== genre));
    input?.focus();
  }

  function clear() {
    onInput("");
    input?.focus();
  }

  /// Lights the next genre, round the end, and slides the row until it is in view.
  async function move(delta: -1 | 1) {
    if (offered.length === 0) return;
    active = (at + delta + offered.length) % offered.length;
    await tick();
    const still = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    document.getElementById(`${id}-${at}`)?.scrollIntoView?.({ block: "nearest", inline: "nearest", behavior: still ? "auto" : "smooth" });
  }

  function onKeydown(event: KeyboardEvent) {
    // A key that picks letters in an input method is not ours, nor is one with a modifier.
    if (event.isComposing || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
    if (event.key === "Backspace" && view.filter === "" && tags.length > 0) {
      event.preventDefault();
      onTags(tags.slice(0, -1));
      return;
    }
    const vertical = event.key === "ArrowDown" || event.key === "ArrowUp";
    if (vertical && !open) show();
    else if (offered.length === 0) return;
    else if (vertical) void move(event.key === "ArrowDown" ? 1 : -1);
    else if (event.key === "ArrowRight" && atEnd()) void move(1);
    // Back along the row; at its first genre the caret moves into the text.
    else if (event.key === "ArrowLeft" && atEnd() && at > 0) void move(-1);
    else if (event.key === "Tab") add(offered[at].name);
    else if (event.key === "Enter") open = false;
    else if (event.key === "Escape") {
      event.stopPropagation();
      open = false;
    } else return;
    event.preventDefault();
  }

  const atEnd = () => input !== null && input.selectionStart === input.value.length;
</script>

<div class="genre-filter">
  <!-- A click beside the text or the tags is a click into the field. -->
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div
    class="field search-input"
    class:used={view.filter !== "" || tags.length > 0}
    onclick={(event) => event.target === event.currentTarget && input?.focus()}
    ontransitionend={edges}
  >
    <div class="line">
      <span class="glass" aria-hidden="true"><Icon name="search" size={15} /></span>
      <div class="text">
        {#if ending !== ""}
          <span class="ending" aria-hidden="true"><span class="typed">{view.filter}</span>{ending}</span>
        {/if}
        <input
          bind:this={input}
          type="text"
          placeholder={t("filter.tracksGenre")}
          aria-label={t("filter.tracksGenre")}
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={offered.length > 0}
          aria-controls={`${id}-list`}
          aria-activedescendant={offered.length > 0 ? `${id}-${at}` : undefined}
          autocomplete="off"
          spellcheck="false"
          data-perf-filter
          value={view.filter}
          oninput={(event) => onInput(event.currentTarget.value)}
          onclick={show}
          onkeydown={onKeydown}
          onblur={() => (open = false)}
        />
      </div>
      {#if view.filter.trim() !== ""}
        <button type="button" class="clear" onclick={clear} aria-label={t("filter.clear")}><Icon name="x" size={14} /></button>
      {/if}
      {#if offered.length > 0}
        <div
          bind:this={row}
          id={`${id}-list`}
          class="offers"
          class:before
          class:after
          role="listbox"
          aria-orientation="horizontal"
          aria-label={t("tagEditor.field.genres")}
          onscroll={edges}
        >
          {#each offered as genre, index (genre.name)}
            <!-- Taken on the press: the field keeps the focus. -->
            <!-- svelte-ignore a11y_click_events_have_key_events -->
            <div
              id={`${id}-${index}`}
              class="offer"
              class:active={index === at}
              role="option"
              tabindex="-1"
              aria-selected={index === at}
              title={t("common.trackCount", { count: genre.tracks })}
              onmousedown={(event) => event.preventDefault()}
              onclick={() => add(genre.name)}
            >
              <span class="name">{genre.name}</span>
              <span class="count tnum">{formatCount(genre.tracks)}</span>
              {#if index === at}<kbd>Tab</kbd>{/if}
            </div>
          {/each}
        </div>
        {#if offered.length > IN_VIEW}
          <!-- For the eye and the mouse: a screen reader counts the options itself. -->
          <button
            type="button"
            class="more tnum"
            tabindex="-1"
            aria-hidden="true"
            onmousedown={(event) => event.preventDefault()}
            onclick={() => void move(1)}
          >{at + 1}/{offered.length}<Icon name="chevron-right" size={13} /></button>
        {/if}
      {/if}
    </div>
    {#if tags.length > 0}
      <ul class="tags" class:beside={offered.length > 0}>
        {#each tags as tag (tag)}
          <li>
            <span class="name">{tag}</span>
            <button type="button" onclick={() => remove(tag)} aria-label={t("filter.removeGenre", { genre: tag })}><Icon name="x" size={12} /></button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {#if view.preparing}
    <Loading label={t("filter.loadingAll")} />
  {/if}
  {#if view.error}
    <span class="muted">{view.error}</span>
    <button type="button" onclick={() => view.retry()}>{t("common.retry")}</button>
  {/if}
</div>

<style>
  /* Takes the toolbar's free width, so what follows (Sort) stays at the right end while the
     field in it widens. */
  .genre-filter {
    display: flex;
    flex: 1 1 340px;
    align-items: center;
    gap: 12px;
    min-width: 0;
  }
  /* A plain filter field until it is used; then it widens once, and keeps that width while there
     is anything in it. */
  .field {
    display: flex;
    flex: 0 1 100%;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px 13px;
    min-width: 0;
    max-width: 300px;
    min-height: 40px;
    padding: 5px 6px 5px 12px;
    cursor: text;
    transition:
      max-width var(--dur-state) var(--ease-enter),
      background var(--dur-state) var(--ease-enter),
      box-shadow var(--dur-state) var(--ease-enter);
  }
  .field:focus-within,
  .field.used {
    max-width: 720px;
  }
  /* The text and the genres offered are one item, so only the tags can take a second line and
     typing never changes the field's height. */
  .line {
    display: flex;
    flex: 1 1 330px;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .glass {
    display: grid;
    flex: none;
    color: var(--text-muted);
  }
  .text {
    position: relative;
    flex: 1 0 116px;
    min-width: 0;
    height: 28px;
    overflow: hidden;
  }
  /* The field around it draws the well and the ring. */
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
  .clear {
    display: grid;
    flex: none;
    place-items: center;
    width: 24px;
    height: 24px;
    border-radius: 6px;
    color: var(--text-muted);
  }
  .clear:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  /* One row that slides under the keys; an edge it goes past fades. */
  .offers {
    --fade: 22px;
    display: flex;
    flex: 0 1 auto;
    gap: 6px;
    min-width: 0;
    overflow-x: auto;
    overscroll-behavior-x: contain;
    scroll-padding-inline: var(--fade);
    scrollbar-width: none;
  }
  .offers.after {
    mask-image: linear-gradient(to right, #000 calc(100% - var(--fade)), transparent);
  }
  .offers.before {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade));
  }
  .offers.before.after {
    mask-image: linear-gradient(to right, transparent, #000 var(--fade), #000 calc(100% - var(--fade)), transparent);
  }
  /* Dashed is an offer, solid is a tag. */
  .offer {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    height: 26px;
    padding: 0 9px;
    border: 1px dashed color-mix(in srgb, var(--accent) 45%, transparent);
    border-radius: 7px;
    color: var(--text-muted);
    font-size: 12.5px;
    font-weight: 600;
    cursor: pointer;
  }
  .offer:hover,
  .offer.active {
    border-color: var(--accent);
    color: var(--text);
  }
  .name {
    max-width: 150px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    color: var(--text-muted);
    font-size: 11.5px;
    font-weight: 500;
  }
  kbd {
    padding: 0 5px;
    border-radius: 4px;
    background: var(--accent);
    color: var(--on-accent);
    font: 700 10.5px/16px var(--font-ui);
  }
  .more {
    display: inline-flex;
    flex: none;
    align-items: center;
    height: 24px;
    padding: 0 2px 0 5px;
    border-radius: 6px;
    color: var(--text-muted);
    font-size: 11.5px;
  }
  .more:hover {
    background: var(--surface-2);
    color: var(--text);
  }
  /* Always at the right end, whatever is typed; more than fit take a line of their own. */
  .tags {
    position: relative;
    display: flex;
    flex: 0 1 auto;
    flex-wrap: wrap;
    justify-content: flex-end;
    gap: 5px;
    min-width: 0;
    margin: 0 0 0 auto;
    padding: 0;
    list-style: none;
  }
  .tags.beside::before {
    content: "";
    position: absolute;
    top: 3px;
    bottom: 3px;
    left: -7px;
    width: 1px;
    background: var(--line);
  }
  .tags li {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    height: 28px;
    padding: 0 4px 0 11px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--accent) 17%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 55%, transparent);
    font-size: 13px;
    font-weight: 600;
  }
  .tags button {
    display: grid;
    flex: none;
    place-items: center;
    width: 20px;
    height: 20px;
    border-radius: 5px;
    color: var(--text-muted);
  }
  .tags button:hover {
    background: var(--surface-3);
    color: var(--text);
  }
  @media (forced-colors: active) {
    .tags li {
      border: 1px solid ButtonText;
    }
    .offer.active {
      border: 1px solid Highlight;
    }
  }
</style>
