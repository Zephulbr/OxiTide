<script lang="ts">
  import { untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import { useFrame, useRemote } from "../context";
  import { clamp, searchAt, smooth } from "../dock";
  import { drags, type Drags } from "../drags";
  import { meaning, swiped, SWIPES } from "../gestures";
  import { t } from "../i18n.svelte";
  import { motion } from "../motion";
  import { Glide, GLIDE, OUT } from "../shell";
  import type { Source } from "../sources.svelte";
  import { textSize, widest } from "../textSize.svelte";

  /// Explore's search (RM2-D24): glass that floats over the small player, where the thumb is, with the source at its
  /// left. A swipe along it changes the source. When the page scrolls, or while you type, it goes down beside the
  /// cover that stays. Tapped and still empty, it shows the last searches over it.
  const { search, sources } = useRemote();
  const { nav, shell } = useFrame();
  const here = $derived(nav.tab === "explore" && !nav.top);

  const SOURCES: Source[] = ["tidal", "local"];
  const nameOf = (source: Source) => (source === "tidal" ? "TIDAL" : t("source.local"));
  /// One source's word in the well, or more where the language or the phone's text size needs it, and how far a finger
  /// goes for the plate to be over the other.
  const WORD_PX = 62;
  let word = WORD_PX;
  /// With texts this large only the source in use has room, as beside the cover that stays.
  const LARGE = 1.25;
  const REACH_PX = 110;

  let root = $state<HTMLElement | null>(null);
  let bar = $state<HTMLElement | null>(null);
  let well = $state<HTMLElement | null>(null);
  let words = $state<HTMLElement | null>(null);
  let input = $state<HTMLInputElement | null>(null);
  let focused = $state(false);
  let recents = $state<HTMLElement | null>(null);
  const showRecent = $derived(focused && !search.asking && search.recent.length > 0);

  /// Which source the plate is on, 0 to 1.
  const plate = new Glide(untrack(() => SOURCES.indexOf(search.source)), () => paint());
  /// How little of the bar there is: only the source in use, and no sign.
  let tight = 0;

  function paint() {
    if (!root || !bar) return;
    const { width } = shell.room;
    const box = searchAt(width || 360, shell.away.at, shell.empty);
    const there = shell.search.at * (1 - smooth(0, 0.35, shell.player.at));
    root.style.width = `${box.width.toFixed(1)}px`;
    root.style.height = `${box.height.toFixed(1)}px`;
    root.style.transform = `translate(${box.x.toFixed(1)}px, ${(box.y + (1 - there) * 62).toFixed(1)}px)`;
    root.style.setProperty("--full", `${box.full.toFixed(0)}px`);
    bar.style.opacity = there.toFixed(3);
    root.style.visibility = there > 0 ? "visible" : "hidden";
    tight = textSize.times > LARGE ? 1 : box.tight;
    if (well) {
      well.style.width = `${(6 + word * (2 - tight)).toFixed(1)}px`;
      well.style.setProperty("--word", `${word.toFixed(1)}px`);
      well.style.setProperty("--at", `${(plate.at * word * (1 - tight)).toFixed(1)}px`);
      well.style.setProperty("--strip", `${(-plate.at * word * tight).toFixed(1)}px`);
    }
    words?.style.setProperty("--tight", tight.toFixed(3));
  }

  $effect(() => {
    void [root, bar, words, textSize.times];
    word = Math.max(WORD_PX, widest(well?.querySelectorAll(".word")) + 10);
    return untrack(() => shell.watch(paint));
  });
  $effect(() => {
    const goal = SOURCES.indexOf(search.source);
    if (plate.goal !== goal) plate.to(goal, 260, GLIDE);
  });

  export function focus() {
    input?.focus();
  }

  function use(source: Source, way?: 1 | -1) {
    if (source === search.source) return;
    search.use(source, way);
    if (motion(1) === 0) return;
    words?.animate?.([{ opacity: 0.15, translate: `${search.way * 48}px 0` }, { opacity: 1, translate: "none" }], {
      duration: 260,
      easing: "cubic-bezier(0.2, 0.7, 0.3, 1)",
    });
  }

  /// With one word showing, that word is the key to the other.
  const press = (source: Source) => use(source === search.source && tight > 0.5 ? search.other() : source);

  let from = 0;
  const swipes: Drags = {
    claim(finger) {
      if (!sources.both || meaning("search", finger.axis!, finger.sign, { lone: false, onTab: true }) !== "source") return false;
      from = SOURCES.indexOf(search.source);
      return true;
    },
    drag(finger) {
      const along = clamp(Math.abs(finger.dx) / REACH_PX);
      plate.set(from + (1 - 2 * from) * along);
      if (!words) return;
      words.style.transform = `translateX(${(finger.dx * 0.5).toFixed(1)}px)`;
      words.style.opacity = (1 - 0.85 * along).toFixed(3);
    },
    end(finger, time, lifted) {
      const way = lifted ? swiped(SWIPES.source, finger.dx, finger.speed("x", time)) : 0;
      if (words) words.style.transform = words.style.opacity = "";
      // What comes in follows the finger: from the right when it went left.
      if (way) use(search.other(), way < 0 ? 1 : -1);
      else plate.to(from, 200, OUT);
    },
  };

  function focusin(event: FocusEvent) {
    if (event.target !== input) return;
    focused = true;
    shell.typing = true;
    shell.hide(1);
  }
  function focusout(event: FocusEvent) {
    if (event.target !== input) return;
    focused = false;
    shell.typing = false;
    if (window.scrollY < 12 || shell.empty) shell.hide(0);
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    search.remember();
    search.look(0);
    input?.blur();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.target !== input) return;
    event.preventDefault();
    input?.blur();
  }

  /// The keyboard may take half the screen: the last searches scroll in what is left over the bar.
  $effect(() => {
    if (!recents) return;
    const panel = recents;
    const seen = window.visualViewport;
    const fit = () => (panel.style.maxHeight = `${Math.max(110, (seen?.height ?? window.innerHeight) - 96)}px`);
    fit();
    seen?.addEventListener("resize", fit);
    return () => seen?.removeEventListener("resize", fit);
  });
</script>

<!-- A tap on one of the last searches leaves the box its focus until it is chosen. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="search" bind:this={root} inert={!here} onfocusin={focusin} onfocusout={focusout} {onkeydown}>
  {#if showRecent}
    <div class="recent glass" bind:this={recents} onmousedown={(event) => event.preventDefault()}>
      <h2 class="muted">{t("search.recent")}</h2>
      <ul>
        {#each search.recent as query (query)}
          <li>
            <button class="again" onclick={() => (search.run(query), input?.blur())}>
              <Icon name="history" size={18} />
              <span class="ellipsis">{query}</span>
            </button>
            <button class="icon-btn" aria-label={t("search.forget", { query })} onclick={() => search.forget(query)}>
              <Icon name="x" size={17} />
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {/if}
  <form class="bar glass" role="search" bind:this={bar} use:drags={swipes} onsubmit={submit}>
    {#if sources.both}
      <div class="source well" bind:this={well} role="group" aria-label={t("source.label")}>
        <i class="plate"></i>
        <div class="strip">
          {#each SOURCES as source (source)}
            <button type="button" class:on={search.source === source} aria-pressed={search.source === source} onclick={() => press(source)}>
              <span class="word">{nameOf(source)}</span>
            </button>
          {/each}
        </div>
      </div>
    {/if}
    <div class="field">
      <div class="words" class:sourced={sources.both} bind:this={words}>
        <span class="sign"><Icon name="search" size={20} /></span>
        <input
          bind:this={input}
          type="search"
          value={search.query}
          oninput={(event) => search.type(event.currentTarget.value)}
          placeholder={t(search.source === "tidal" ? "search.label" : "search.labelLocal")}
          aria-label={t(search.source === "tidal" ? "search.label" : "search.labelLocal")}
          enterkeyhint="search"
          autocomplete="off"
          autocapitalize="off"
          spellcheck="false"
        />
      </div>
    </div>
    {#if search.query}
      <button type="button" class="icon-btn" aria-label={t("search.clear")} onclick={() => (search.type(""), input?.focus())}>
        <Icon name="x" size={18} />
      </button>
    {/if}
  </form>
</div>

<style>
  .search {
    position: absolute;
    left: 0;
    top: 0;
    pointer-events: auto;
    visibility: hidden;
  }
  .bar {
    --fill: var(--remote-glass-bar);
    --spot: 70%;
    display: flex;
    align-items: center;
    height: 100%;
    border-radius: 999px;
    overflow: clip;
    /* Up and down is the page's. */
    touch-action: pan-y;
  }
  .bar:focus-within:has(input:focus) {
    box-shadow:
      0 0 0 1.5px color-mix(in srgb, var(--accent) 70%, transparent),
      var(--shadow-glass);
  }
  .source {
    position: relative;
    flex: none;
    height: 42px;
    margin-left: 4px;
    border-radius: 999px;
    overflow: hidden;
  }
  .plate {
    position: absolute;
    left: 3px;
    top: 3px;
    bottom: 3px;
    width: var(--word, 62px);
    border-radius: 999px;
    transform: translateX(var(--at, 0));
  }
  .strip {
    position: relative;
    display: flex;
    height: 100%;
    margin-left: 3px;
    transform: translateX(var(--strip, 0));
  }
  .strip button {
    flex: none;
    width: var(--word, 62px);
    padding: 0 5px;
    font-size: 13.5px;
    font-weight: 650;
    color: var(--text-soft);
    transition: color var(--dur-state) var(--ease-enter);
  }
  .word {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .strip .on {
    color: var(--text);
  }
  .strip button:focus-visible {
    border-radius: 999px;
    outline-offset: -4px;
  }
  .field {
    flex: 1;
    min-width: 0;
    height: 100%;
    overflow: hidden;
    color: var(--text-soft);
  }
  .words {
    display: flex;
    align-items: center;
    height: 100%;
    padding-left: 12px;
  }
  .sign {
    display: grid;
    flex: none;
    width: 20px;
    margin-right: 9px;
  }
  .sourced .sign {
    margin-right: calc(9px - 29px * var(--tight, 0));
    opacity: calc(1 - var(--tight, 0));
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: 0;
    background: none;
    font-size: 16px;
    color: var(--text);
    text-overflow: ellipsis;
  }
  input::placeholder {
    color: var(--text-soft);
    opacity: 1;
  }
  input::-webkit-search-cancel-button {
    display: none;
  }
  .bar .icon-btn {
    flex: none;
  }
  .recent {
    /* Lines of text stand on it, so it is the denser of the two glasses. */
    --fill: var(--remote-glass);
    position: absolute;
    left: 0;
    bottom: calc(100% + 8px);
    width: var(--full, 100%);
    padding: 5px;
    border-radius: 26px;
    overflow-y: auto;
    overscroll-behavior: contain;
    scrollbar-width: none;
    transform-origin: 50% 100%;
    animation: up var(--dur-view) var(--ease-enter);
  }
  @keyframes up {
    from {
      opacity: 0;
      transform: translateY(10px) scale(0.98);
    }
  }
  h2 {
    padding: 8px 13px 4px;
    font-family: var(--font-ui);
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
  }
  .again {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    min-height: 46px;
    padding: 0 13px;
    border-radius: 21px;
    font-weight: 600;
    text-align: left;
  }
  .again :global(svg) {
    flex: none;
    color: var(--text-soft);
  }
  .again:active {
    background: var(--surface-2);
  }
</style>
