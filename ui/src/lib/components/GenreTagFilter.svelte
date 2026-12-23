<script lang="ts">
  import { untrack } from "svelte";
  import type { GenreHit } from "../api";
  import { matchGenres } from "../genreMatch";
  import { t } from "../i18n.svelte";
  import type { TrackView } from "../trackView.svelte";
  import Icon from "./Icon.svelte";
  import Loading from "./Loading.svelte";

  /// The track filter with genres in it: the words typed filter the list as anywhere else, and a
  /// genre they name is offered under the field. Picked, it becomes a tag at the field's right
  /// end, so typing always starts at the left; every tag narrows the list further. Enter takes
  /// the first genre offered, Backspace in the empty field takes the last tag away.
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

  /// Genres offered at once.
  const OFFERED = 8;

  const id = $props.id();
  let input = $state<HTMLInputElement | null>(null);
  let genres = $state.raw<GenreHit[]>([]);
  /// The list is closed after a pick, by Escape and without the focus, until the next letter.
  let open = $state(false);
  let active = $state(0);
  let asked = 0;

  const offered = $derived(open ? matchGenres(genres, view.filter).slice(0, OFFERED) : []);
  const at = $derived(Math.min(active, Math.max(0, offered.length - 1)));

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

  function onKeydown(event: KeyboardEvent) {
    if (event.key === "Backspace" && view.filter === "" && tags.length > 0) {
      event.preventDefault();
      onTags(tags.slice(0, -1));
      return;
    }
    if (offered.length === 0) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      active = (at + (event.key === "ArrowDown" ? 1 : -1) + offered.length) % offered.length;
    } else if (event.key === "Enter") {
      event.preventDefault();
      add(offered[at].name);
    } else if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      open = false;
    }
  }
</script>

<div class="genre-filter">
  <!-- A click beside the text or the tags is a click into the field. -->
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="field search-input" onclick={(event) => event.target === event.currentTarget && input?.focus()}>
    <span class="glass" aria-hidden="true"><Icon name="search" size={15} /></span>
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
      onkeydown={onKeydown}
      onblur={() => (open = false)}
    />
    {#if view.filter.trim() !== ""}
      <button type="button" class="clear" onclick={() => onInput("")} aria-label={t("filter.clear")}><Icon name="x" size={14} /></button>
    {/if}
    {#if tags.length > 0}
      <ul class="tags">
        {#each tags as tag (tag)}
          <li>
            <span class="tag-name">{tag}</span>
            <button type="button" onclick={() => remove(tag)} aria-label={t("filter.removeGenre", { genre: tag })}><Icon name="x" size={12} /></button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {#if offered.length > 0}
    <div class="offer list-glass">
      <p id={`${id}-head`}>{t("tagEditor.field.genres")}</p>
      <div id={`${id}-list`} role="listbox" aria-labelledby={`${id}-head`}>
        {#each offered as genre, index (genre.name)}
          <!-- Taken on the press: the field keeps the focus. -->
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div
            id={`${id}-${index}`}
            class="option"
            class:active={index === at}
            role="option"
            tabindex="-1"
            aria-selected={index === at}
            onmouseenter={() => (active = index)}
            onmousedown={(event) => event.preventDefault()}
            onclick={() => add(genre.name)}
          >
            <span class="name">{genre.name}</span>
            <span class="count tnum">{t("common.trackCount", { count: genre.tracks })}</span>
          </div>
        {/each}
      </div>
    </div>
  {/if}
</div>
{#if view.preparing}
  <Loading label={t("filter.loadingAll")} />
{/if}
{#if view.error}
  <span class="muted">{view.error}</span>
  <button type="button" onclick={() => view.retry()}>{t("common.retry")}</button>
{/if}

<style>
  .genre-filter {
    position: relative;
    flex: 1 1 340px;
    min-width: 0;
  }
  .field {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 5px 8px;
    min-height: 40px;
    padding: 5px 7px 5px 12px;
    cursor: text;
  }
  .glass {
    display: grid;
    flex: none;
    color: var(--text-muted);
  }
  /* The field around it draws the well and the ring. */
  .field input {
    flex: 1 1 150px;
    min-width: 0;
    height: 28px;
    padding: 0;
    border: 0;
    outline: none;
    background: none;
    box-shadow: none;
    color: var(--text);
    font: inherit;
  }
  .field input::placeholder {
    color: var(--text-muted);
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
  /* Always at the right end, whatever is typed; more than fit take a line of their own. */
  .tags {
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
  .tag-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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
  .offer {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 50;
    width: min(380px, 100%);
  }
  .offer p {
    margin: 0;
    padding: 4px 10px 5px;
    color: var(--text-muted);
    font-size: 12px;
  }
  .option {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 14px;
    padding: 7px 10px;
    border-radius: 6px;
    cursor: pointer;
  }
  .option.active {
    background: var(--surface-2);
  }
  .name {
    min-width: 0;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    flex: none;
    color: var(--text-muted);
    font-size: 12px;
  }
  @media (forced-colors: active) {
    .tags li {
      border: 1px solid ButtonText;
    }
    .option.active {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
