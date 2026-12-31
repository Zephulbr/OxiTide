<script lang="ts">
  import { flushSync, untrack } from "svelte";
  import Icon from "../../lib/components/Icon.svelte";
  import { useFrame, useRemote } from "../context";
  import { clamp, keysAt, smooth } from "../dock";
  import { drags, type Drags } from "../drags";
  import { focusOn, ringed } from "../focus";
  import { meaning, swiped, SWIPES } from "../gestures";
  import { t } from "../i18n.svelte";
  import { roundKeys, type PageKeys } from "../keys.svelte";
  import { TABS } from "../routes";
  import { Glide, GLIDE } from "../shell";
  import { textSize, widest } from "../textSize.svelte";
  import SourceKeys from "./SourceKeys.svelte";

  /// What the page has to press, where the thumb is: glass over the small player, which goes down beside the cover that
  /// stays when the page scrolls, like Explore's search bar. From the left the menu, Play, Shuffle and the search. The
  /// search opens into a box, and the other keys go to the left to make room for it.
  const { keys, actions } = useRemote();
  const { nav, shell } = useFrame();

  /// A key (less where five of them would not fit), the glass round them, and the least a search has to have to be of
  /// use.
  const KEY_PX = 46;
  const PAD_PX = 3;
  const BOX_PX = 128;
  /// The two sources: as wide as this or as their words need, or less on a narrow phone.
  const SOURCES_PX = { most: 126, least: 104 };

  const mine = $derived(keys.shown(nav.tab));
  const on = $derived(mine !== null && (roundKeys(mine) > 0 || !!mine.source));
  /// The bar goes with what it had. `at` is the tab it belongs to; a swipe takes it along.
  let shown = $state.raw<{ keys: PageKeys; at: number | null } | null>(null);
  $effect.pre(() => {
    if (on) shown = { keys: mine!, at: keys.top ? null : TABS.indexOf(nav.tab) };
  });

  const it = $derived(shown?.keys ?? null);
  const list = $derived(it?.list ?? null);
  const nothing = $derived(!list || list.shown.length === 0 || list.preparing);
  const find = $derived(it?.find?.long ? it.find : null);
  const round = $derived(it ? roundKeys(it) : 0);

  /* ---- The search ---- */

  let input = $state<HTMLInputElement | null>(null);
  let wanted = $state(false);
  const searching = $derived(find !== null && on && (wanted || find.query !== ""));

  function openSearch() {
    wanted = true;
    // The keyboard comes up only for a box that is there while the finger's tap still counts.
    flushSync();
    input?.focus();
  }
  /// The focus goes from the box back to the key that opened it.
  function closeSearch() {
    const ring = ringed();
    if (find) find.query = "";
    wanted = false;
    input?.blur();
    flushSync();
    focusOn(root?.querySelector<HTMLElement>(".field button"), ring);
  }
  // Another page's search is another search.
  $effect.pre(() => {
    void it;
    untrack(() => (wanted = false));
  });

  function focusin(event: FocusEvent) {
    if (event.target !== input) return;
    shell.typing = true;
    shell.hide(1);
  }
  function focusout(event: FocusEvent) {
    if (event.target !== input) return;
    shell.typing = false;
    if (window.scrollY < 12 || shell.empty) shell.hide(0);
    if (!find?.query) wanted = false;
  }
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.target !== input) return;
    event.preventDefault();
    closeSearch();
  }
  function submit(event: SubmitEvent) {
    event.preventDefault();
    input?.blur();
  }

  /* ---- Where it is ---- */

  let root = $state<HTMLElement | null>(null);
  let strip = $state<HTMLElement | null>(null);

  const paint = () => {
    if (!root || !strip) return;
    const { width } = shell.room;
    const at = shown?.at ?? null;
    const here = at === null ? 1 : Math.max(0, 1 - Math.abs(shell.tab.at - at));
    const there = shell.keys.at * here * (1 - smooth(0, 0.35, shell.player.at));
    const place = (content: number, wide: number) => keysAt(width || 360, shell.away.at, shell.empty, content, wide);
    const key = Math.min(KEY_PX, (place(0, 1).width - 2 * PAD_PX) / Math.max(1, round));
    const free = (wide: number) => wide - 2 * PAD_PX - round * key;
    const sources = (all: number) => (it?.source ? clamp(all, SOURCES_PX.least, Math.max(SOURCES_PX.most, words)) : 0);
    const lead = sources(free(place(0, 1).width));
    const box = place(size.at + lead, open.at);
    root.style.width = `${box.width.toFixed(1)}px`;
    root.style.height = `${box.height.toFixed(1)}px`;
    root.style.transform = `translate(${box.x.toFixed(1)}px, ${(box.y + (1 - there) * 62).toFixed(1)}px)`;
    root.style.opacity = there.toFixed(3);
    root.style.visibility = there > 0 ? "visible" : "hidden";
    // Where the box would have too little beside the cover, the first key goes out at the left. The box has the search
    // key's place too.
    const least = free(keysAt(width || 360, 1, shell.empty, 0, 1).width);
    const tight = least - sources(least) + key < BOX_PX;
    const short = tight ? smooth(0.1, 0.75, shell.away.at) * open.at : 0;
    strip.style.setProperty("--lead", `${lead.toFixed(1)}px`);
    root.style.setProperty("--key", `${key.toFixed(1)}px`);
    strip.style.marginLeft = `${(-short * (lead || key)).toFixed(1)}px`;
    strip.classList.toggle("short", short > 0.5);
  };
  /// How far the search is open, and how wide the round keys are together.
  const open = new Glide(0, () => paint());
  const size = new Glide(0, () => paint());

  let words = 0;
  $effect(() => {
    void [root, shown, round, textSize.times];
    // Each has 4 at its sides, and the well and the glass have theirs.
    words = 2 * widest(strip?.querySelectorAll(".lead .ellipsis")) + 26;
    return untrack(() => shell.watch(paint));
  });
  $effect(() => {
    const goal = searching ? 1 : 0;
    untrack(() => open.to(goal, 260, GLIDE));
  });
  $effect(() => {
    const goal = round * KEY_PX + 2 * PAD_PX;
    // The first time, and while it is not there, there is nothing to see it grow from.
    untrack(() => (shell.keys.at > 0.05 ? size.to(goal, 260, GLIDE) : size.set(goal)));
  });
  // On the first page there is, it is there from the start.
  let placed = false;
  $effect(() => {
    const goal = on ? 1 : 0;
    untrack(() => (placed ? shell.keys.to(goal, 280, GLIDE) : shell.keys.set(goal)));
    placed = true;
  });

  /* ---- A swipe along it changes the source, as in Explore ---- */

  const swipes: Drags = {
    claim: (finger) =>
      !!it?.source && meaning("search", finger.axis!, finger.sign, { lone: false, onTab: true }) === "source",
    drag() {},
    end(finger, time, lifted) {
      const source = it?.source;
      if (!source || !lifted || !swiped(SWIPES.source, finger.dx, finger.speed("x", time))) return;
      source.use(source.now === "tidal" ? "local" : "tidal");
    },
  };
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="keys" bind:this={root} inert={!on} onfocusin={focusin} onfocusout={focusout} {onkeydown}>
  {#if it}
    <div class="bar glass" role="group" aria-label={it.title} use:drags={swipes}>
      <div class="strip" bind:this={strip}>
        {#if it.source}
          <div class="lead"><SourceKeys source={it.source.now} onpick={(source) => it.source?.use(source)} /></div>
        {/if}
        {#if it.menu?.length}
          <button
            class="icon-btn"
            aria-label={t("row.more", { title: it.title })}
            onclick={() => (actions.sheet = { title: it.title, items: it.menu ?? [] })}
          >
            <Icon name="ellipsis" size={22} />
          </button>
        {/if}
        {#if list}
          <button
            class="key primary round play"
            disabled={nothing}
            aria-label={list.sounding ? t("np.pause") : t("np.play")}
            aria-busy={list.preparing}
            onclick={() => list.press()}
          >
            {#if list.preparing}
              <span class="spinner" aria-hidden="true"></span>
            {:else}
              <Icon name={list.sounding ? "pause" : "play"} size={21} />
            {/if}
          </button>
          {#if it.second}
            <button class="icon-btn" aria-label={it.second.label} title={it.second.label} onclick={it.second.run}>
              <Icon name={it.second.icon} size={21} />
            </button>
          {:else}
            <button class="icon-btn" aria-label={t("np.shuffle")} disabled={nothing} onclick={() => list.playAll(true)}>
              <Icon name="shuffle" size={20} />
            </button>
          {/if}
        {/if}
        {#if it.sort}
          <button class="icon-btn" aria-label={it.sort.label} title={it.sort.label} onclick={it.sort.run}>
            <Icon name="arrow-up-down" size={20} />
          </button>
        {/if}
        {#if it.hearted}
          <button
            class="icon-btn fill"
            class:on={it.hearted.on}
            aria-pressed={it.hearted.on}
            aria-label={it.hearted.label}
            title={it.hearted.label}
            onclick={it.hearted.toggle}
          >
            <Icon name="heart" size={20} />
          </button>
        {/if}
      </div>
      {#if find}
        <form class="field" class:searching role="search" onsubmit={submit}>
          {#if searching}
            <input
              bind:this={input}
              type="search"
              value={find.query}
              oninput={(event) => (find.query = event.currentTarget.value)}
              placeholder={find.label}
              aria-label={find.label}
              enterkeyhint="search"
              autocomplete="off"
              autocapitalize="off"
              spellcheck="false"
            />
            <button type="button" class="icon-btn" aria-label={t("filter.clear")} onclick={closeSearch}>
              <Icon name="x" size={18} />
            </button>
          {:else}
            <button type="button" class="icon-btn" aria-label={find.label} title={find.label} onclick={openSearch}>
              <Icon name="search" size={21} />
            </button>
          {/if}
        </form>
      {/if}
    </div>
    <p class="wait" role="status">{list?.preparing ? t("list.loadingAll") : ""}</p>
  {/if}
</div>

<style>
  .keys {
    position: absolute;
    left: 0;
    top: 0;
    visibility: hidden;
    pointer-events: auto;
  }
  .bar {
    --fill: var(--remote-glass-bar);
    --spot: 50%;
    display: flex;
    align-items: center;
    height: 100%;
    /* With the glass's own edge of 1: 3 at either end. */
    padding: 0 2px;
    border-radius: 999px;
    overflow: clip;
    /* Up and down is the page's. */
    touch-action: pan-y;
  }
  .bar:has(input:focus) {
    box-shadow:
      0 0 0 1.5px color-mix(in srgb, var(--accent) 70%, transparent),
      var(--shadow-glass);
  }
  .strip {
    flex: none;
    display: flex;
    align-items: center;
  }
  .lead {
    flex: none;
    width: var(--lead);
    padding: 0 3px 0 1px;
  }
  /* What has gone out at the left is not there for a key or a screen reader either. */
  .strip:global(.short) > :first-child {
    visibility: hidden;
  }
  .bar .icon-btn {
    flex: none;
    width: var(--key, 46px);
    height: 46px;
    color: var(--text);
  }
  .bar .icon-btn.on {
    color: var(--accent);
  }
  .bar .icon-btn:focus-visible {
    border-radius: 50%;
    outline-offset: -3px;
  }
  .bar .play {
    width: calc(var(--key, 46px) - 4px);
    height: calc(var(--key, 46px) - 4px);
    margin: 0 2px;
    position: relative;
  }
  /* The finger gets as much as at the other keys. */
  .play::after {
    content: "";
    position: absolute;
    inset: -2px;
    border-radius: 50%;
  }
  .play :global(svg path),
  .play :global(svg polygon),
  .play :global(svg rect) {
    fill: currentColor;
  }
  .play:disabled:has(.spinner) {
    opacity: 1;
  }
  .spinner {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid color-mix(in srgb, currentColor 30%, transparent);
    border-top-color: currentColor;
    animation: spin 0.9s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
  .field {
    flex: 1;
    min-width: var(--key, 46px);
    height: 100%;
    display: flex;
    align-items: center;
    overflow: hidden;
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0 0 0 10px;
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
  .wait {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>