<script lang="ts">
  import { onMount, tick } from "svelte";
  import { articleSplit, type IndexArtist } from "../artistIndex";
  import { cancelArtistOpen } from "../artistOpen";
  import { OTHER_SECTION, sectionOf, type ArtistGroup } from "../artistSort";
  import { t } from "../i18n.svelte";
  import type { Route } from "../nav.svelte";
  import type { Toasts } from "../toasts.svelte";
  import ArtistPortrait from "./ArtistPortrait.svelte";
  import ArtistSpotlight from "./ArtistSpotlight.svelte";
  import Icon from "./Icon.svelte";
  import LetterPicker from "./LetterPicker.svelte";

  /// The Artists pages in name order (TIDAL's and Local's): an index down the left, each
  /// section's letter in a column of its own (so letters never collide, whatever the
  /// window), and beside it a panel (`ArtistSpotlight`) for the artist under the pointer
  /// or the keyboard. A click opens the artist's page. A section's letter opens the jump
  /// (`LetterPicker`); typing a letter in the list jumps too. Below 760px of page (the
  /// queue dock open on a small window) the panel gives way and the list stands alone.
  let {
    groups,
    lead,
    toasts,
    onOpen,
    onOpenRoute,
    arrive = false,
  }: {
    groups: readonly ArtistGroup<IndexArtist>[];
    /// A row before the first section, with no letter (the own profile).
    lead?: IndexArtist | null;
    toasts: Toasts;
    onOpen: (artist: IndexArtist) => void;
    onOpenRoute: (route: Route) => void;
    arrive?: boolean;
  } = $props();

  /// The pointer's rest before the panel follows it, so a sweep across rows on the
  /// way to the panel does not change it.
  const REST_MS = 90;

  let list = $state<HTMLElement | null>(null);
  let spot = $state<ArtistSpotlight | null>(null);
  let chosen = $state<string | null>(null);
  let restTimer: ReturnType<typeof setTimeout> | undefined;
  let picking = $state<{ current: string; rect: { left: number; top: number; width: number; height: number } } | null>(
    null,
  );

  const all = $derived([...(lead ? [lead] : []), ...groups.flatMap((group) => group.artists)]);
  /// The artist the panel shows: the one picked last while it is still listed, else the first.
  const selected = $derived(all.find((artist) => artist.key === chosen) ?? all[0] ?? null);
  const counts = $derived(new Map(groups.map((group) => [group.letter, group.artists.length])));

  function sectionName(letter: string): string {
    if (letter === "#") return t("artists.section.numbers");
    if (letter === OTHER_SECTION) return t("artists.section.other");
    return letter;
  }

  function select(artist: IndexArtist) {
    clearTimeout(restTimer);
    chosen = artist.key;
  }

  function rest(artist: IndexArtist, event: PointerEvent) {
    if (event.pointerType === "touch") return;
    clearTimeout(restTimer);
    restTimer = setTimeout(() => (chosen = artist.key), REST_MS);
  }

  function activate(artist: IndexArtist) {
    if (artist.ref === null) {
      select(artist);
      return;
    }
    open(artist);
  }

  /// Opens the artist's page; the panel, when it shows that artist, grows into it.
  function open(artist: IndexArtist) {
    clearTimeout(restTimer);
    if (selected?.key === artist.key) spot?.beginOpen();
    onOpen(artist);
  }

  // Back before the artist's page was up: its opening is over.
  onMount(cancelArtistOpen);

  function rows(): HTMLButtonElement[] {
    return [...(list?.querySelectorAll<HTMLButtonElement>("button.row") ?? [])];
  }

  function focusRow(button: HTMLButtonElement | undefined, scroll = true) {
    if (!button) return;
    button.focus({ preventScroll: !scroll });
    if (scroll) button.scrollIntoView({ block: "nearest" });
  }

  /// The first row of a section, focused and shown, its section at the top.
  async function jumpTo(letter: string) {
    const section = list?.querySelector<HTMLElement>(`[data-section="${CSS.escape(letter)}"]`);
    if (!section) return;
    const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
    section.scrollIntoView({ block: "start", behavior: reduced ? "auto" : "smooth" });
    focusRow(section.querySelector<HTMLButtonElement>("button.row") ?? undefined, false);
  }

  /// Arrows, Home and End move between rows; a letter (or a digit, for "#") jumps to its
  /// section. A key the list takes is not a global shortcut too.
  function onKeydown(event: KeyboardEvent) {
    if (event.ctrlKey || event.altKey || event.metaKey) return;
    const buttons = rows();
    const at = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    const moves: Record<string, number> = {
      ArrowDown: at + 1,
      ArrowUp: at - 1,
      PageDown: at + 10,
      PageUp: at - 10,
      Home: 0,
      End: buttons.length - 1,
    };
    if (event.key in moves) {
      event.preventDefault();
      focusRow(buttons[Math.max(0, Math.min(buttons.length - 1, moves[event.key]))]);
      return;
    }
    if ([...event.key].length === 1 && event.key.trim() !== "") {
      event.preventDefault();
      void jumpTo(sectionOf(event.key));
    }
  }

  /// The nearest ancestor that scrolls (the app's `.main`).
  function scroller(node: HTMLElement): HTMLElement | null {
    for (let el = node.parentElement; el; el = el.parentElement) {
      const overflow = getComputedStyle(el).overflowY;
      if (overflow === "auto" || overflow === "scroll") return el;
    }
    return null;
  }

  /// Opens the jump over the part of the index that is on screen.
  function openPicker(letter: string) {
    if (!list) return;
    const box = list.getBoundingClientRect();
    const view = scroller(list)?.getBoundingClientRect() ?? { top: 0, bottom: window.innerHeight };
    const top = Math.max(box.top, view.top + 8);
    const bottom = Math.min(box.bottom, view.bottom - 8);
    // At least the keys' own height, even for a short list.
    const height = Math.max(bottom - top, 480);
    picking = { current: letter, rect: { left: box.left, top, width: box.width, height } };
  }

  async function pick(letter: string) {
    picking = null;
    await tick();
    await jumpTo(letter);
  }
</script>

{#snippet row(artist: IndexArtist)}
  {@const [article, rest_] = articleSplit(artist.name)}
  <li>
    <button
      type="button"
      class="row"
      class:on={selected?.key === artist.key}
      tabindex={selected?.key === artist.key ? 0 : -1}
      onclick={() => activate(artist)}
      onfocus={() => select(artist)}
      onpointerenter={(event) => rest(artist, event)}
      onpointerleave={() => clearTimeout(restTimer)}
    >
      <span class="face"><ArtistPortrait picture={artist.picture} covers={artist.covers} name={artist.name} size={80} /></span>
      <span class="text">
        <span class="nm" title={artist.name}>{#if article}<span class="the">{article}</span> {rest_}{:else}{artist.name}{/if}</span>
        {#if artist.sub}<span class="sub">{artist.sub}</span>{/if}
      </span>
    </button>
  </li>
{/snippet}

<div class="artist-index" class:arrive>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="list" bind:this={list} onkeydown={onKeydown}>
    {#if lead}
      <ul class="rows lead" role="list">{@render row(lead)}</ul>
    {/if}
    {#each groups as group (group.letter)}
      <section class="sec" data-section={group.letter} aria-label={sectionName(group.letter)}>
        <div class="letter-col">
          <button
            type="button"
            class="letter"
            title={t("artists.jumpTo")}
            aria-label={`${sectionName(group.letter)}, ${t("artists.jumpTo")}`}
            aria-haspopup="dialog"
            onclick={() => openPicker(group.letter)}
          >
            {#if group.letter === OTHER_SECTION}<Icon name="globe" size={20} />{:else}{group.letter}{/if}
          </button>
        </div>
        <ul class="rows" role="list">
          {#each group.artists as artist (artist.key)}{@render row(artist)}{/each}
        </ul>
      </section>
    {/each}
  </div>
  {#if selected}
    <aside class="spot-col">
      <ArtistSpotlight
        bind:this={spot}
        artist={selected}
        {toasts}
        onOpen={selected.ref !== null ? () => open(selected) : undefined}
        {onOpenRoute}
      />
    </aside>
  {/if}
</div>

{#if picking}
  <LetterPicker
    {counts}
    current={picking.current}
    rect={picking.rect}
    onPick={(letter) => void pick(letter)}
    onClose={() => (picking = null)}
  />
{/if}

<style>
  /* The index and the panel beside it; the page is the size container (a query, not
     a JS count: AGENTS.md). */
  /* The panel runs to the page's right edge, under the header's controls; with the room
     it sets its tracks beside its albums (ArtistSpotlight). */
  .artist-index {
    display: grid;
    grid-template-columns: minmax(0, 300px) minmax(0, 1fr);
    align-items: start;
    gap: 24px;
    padding-top: 18px;
  }
  @container (max-width: 760px) {
    .artist-index {
      grid-template-columns: minmax(0, 1fr);
    }
    .spot-col {
      display: none;
    }
  }
  .arrive .list,
  .arrive .spot-col {
    animation: index-in var(--dur-view) var(--ease-enter) backwards;
  }
  @keyframes index-in {
    from {
      opacity: 0;
      transform: translateY(var(--rise));
    }
  }
  /* The panel stays beside the list as the page scrolls. */
  .spot-col {
    position: sticky;
    top: 16px;
    max-height: calc(100dvh - var(--player-height) - 96px);
    overflow: auto;
    scrollbar-width: thin;
  }
  .rows {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .rows.lead {
    margin-left: 34px;
    margin-bottom: 8px;
  }
  /* A section: its letter in its own column, the rows beside it, a hairline between. */
  .sec {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr);
    scroll-margin-top: 12px;
  }
  .sec + .sec {
    margin-top: 8px;
    padding-top: 8px;
    border-top: 1px solid var(--line);
  }
  /* The letter stays in view while its section scrolls by. */
  .letter-col {
    position: relative;
  }
  .letter {
    position: sticky;
    top: 8px;
    display: grid;
    place-items: center;
    width: 30px;
    height: 34px;
    margin-top: 6px;
    border-radius: 8px;
    color: color-mix(in srgb, var(--text) 40%, transparent);
    font-family: var(--font-display);
    font-size: 22px;
    font-weight: 800;
    letter-spacing: -0.02em;
  }
  .letter:hover {
    color: var(--text);
    background: var(--surface-2);
  }
  .letter:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .row {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 6px 10px 6px 6px;
    border-radius: 10px;
    text-align: left;
    color: inherit;
  }
  .row:hover {
    background: var(--surface-1);
  }
  /* The artist the panel shows. */
  .row.on {
    background: color-mix(in srgb, var(--accent) 16%, transparent);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 28%, transparent);
  }
  .row:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .face {
    width: 40px;
    border-radius: 50%;
    box-shadow: 0 0 0 1px var(--line);
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }
  .nm {
    display: -webkit-box;
    overflow: hidden;
    font-size: 14.5px;
    font-weight: 650;
    line-height: 1.25;
    overflow-wrap: anywhere;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  /* "The" files under the next word, so it is set lighter. */
  .the {
    font-weight: 500;
    color: var(--text-muted);
  }
  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }
  @media (prefers-reduced-motion: reduce) {
    .arrive .list,
    .arrive .spot-col {
      animation: none;
    }
  }
  @media (forced-colors: active) {
    .row.on {
      outline: 1px solid Highlight;
      outline-offset: -1px;
    }
  }
</style>
