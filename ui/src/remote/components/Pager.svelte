<script lang="ts">
  import { flushSync, onMount, untrack, type Snippet } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { useFrame } from "../context";
  import type { Flights } from "../coverFlight";
  import { clamp } from "../dock";
  import { drags, type Drags } from "../drags";
  import { focusOn, ringed } from "../focus";
  import { meaning, swiped, SWIPES, tabRule } from "../gestures";
  import { motion } from "../motion";
  import type { OpenPage } from "../nav.svelte";
  import { TABS, type Tab } from "../routes";
  import { GLIDE, Glide } from "../shell";
  import { songAt, type Song } from "../songs";

  /// The pages (RM2-D5, D6): the three tabs beside each other, and what is open over them. All of them stay loaded,
  /// each at its own place, and one is shown. The document itself scrolls, so the browser's address bar hides; the
  /// page beside is laid over at the place it was left while a finger brings it in. (Tried on the owner's phone:
  /// `plans/notes/2026-12-31-v2.1-phone-shell-spike.md`.)
  let {
    tab: tabPage,
    page: openPage,
    flights,
  }: { tab: Snippet<[Tab]>; page: Snippet<[OpenPage]>; flights: Flights } = $props();

  const { nav, shell } = useFrame();

  /// The tabs loaded so far. The others follow once the first one had its turn.
  const loaded = new SvelteSet<Tab>([untrack(() => nav.tab)]);
  const top = $derived(nav.top?.key ?? nav.tab);
  const covered = $derived(nav.has("player") || nav.has("sheet"));

  let stage = $state<HTMLElement | null>(null);
  const els: Record<string, HTMLElement | null> = $state({});

  /* ---- Each page at its own place ---- */

  /// Where a page was left.
  const kept = new Map<string, number>();
  let shown = untrack(() => top);
  /// The page before this one: its cover on the way back, the link that opened it, and whether keys brought us here.
  let before: { leaving: ReturnType<Flights["leave"]>; link: HTMLElement | null; keyed: boolean } | null = null;

  $effect.pre(() => {
    const next = top;
    if (next === shown) return;
    kept.set(shown, window.scrollY);
    const back = kept.has(next) && !isTab(shown) && !nav.pages.some((page) => page.key === shown);
    before = {
      leaving: back ? flights.leave(shown, els[shown] ?? null) : null,
      link: back ? flights.link(shown) : null,
      keyed: ringed(),
    };
    shown = next;
  });

  const isTab = (key: string) => (TABS as readonly string[]).includes(key);

  /// A page that comes up, or is there again. Its keys are where the reader was going, or has been.
  function show(key: string, page: HTMLElement, again: boolean) {
    if (again) flights.back(page, before?.leaving ?? null);
    else flights.arrive(key, page);
    const link = before?.link;
    const goal = again ? (link && page.contains(link) ? link : null) : page.querySelector<HTMLElement>(".back");
    focusOn(goal, before?.keyed ?? false);
  }

  let first = true;
  // Under the open player nothing of the page is drawn. Once it is told to close, all of it is: a page that a link in the
  // player opens takes the focus (below), and what is hidden can't.
  $effect(() => {
    if (!stage) return;
    const node = stage;
    const open = nav.has("player");
    return shell.watch(() => node.classList.toggle("under", open && shell.player.at >= 1));
  });

  $effect(() => {
    const key = top;
    untrack(() => {
      loaded.add(nav.tab);
      const again = kept.has(key);
      for (const old of kept.keys()) if (!isTab(old) && !nav.pages.some((page) => page.key === old)) kept.delete(old);
      flights.keep(nav.pages.map((page) => page.key));
      if (first) {
        first = false;
        shell.arrived(window.scrollY);
        return;
      }
      window.scrollTo(0, kept.get(key) ?? 0);
      shell.arrived(window.scrollY);
      const page = els[key];
      if (page && !swipe) show(key, page, again);
      before = null;
    });
  });

  // The plate on the tabs, and Explore's search bar. A swipe has them already.
  let placed = false;
  $effect(() => {
    const at = TABS.indexOf(nav.tab);
    const search = nav.tab === "explore" && !nav.top ? 1 : 0;
    untrack(() => {
      if (!placed) {
        shell.tab.set(at);
        shell.search.set(search);
      } else if (!swipe) {
        shell.tab.to(at, 300, GLIDE);
        shell.search.to(search, 300, GLIDE);
      }
      placed = true;
    });
  });

  /// To the top of the page. True when it was there already.
  export function toTop(): boolean {
    const there = window.scrollY < 1;
    window.scrollTo({ top: 0, behavior: motion(1) > 0 ? "smooth" : "auto" });
    shell.hide(0);
    return there;
  }

  /// A tab's page is about to be made anew: it starts at its top.
  export function forget(tab: Tab) {
    kept.delete(tab);
    if (top === tab) window.scrollTo(0, 0);
  }

  onMount(() => {
    history.scrollRestoration = "manual";
    const rest = setTimeout(() => TABS.forEach((tab) => loaded.add(tab)), 1200);
    const onScroll = () => {
      if (swipe) return;
      shell.scrolled(window.scrollY, document.documentElement.scrollHeight - window.innerHeight);
    };
    window.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      clearTimeout(rest);
      window.removeEventListener("scroll", onScroll);
    };
  });

  /* ---- Typing: the tabs and the title are out of the way ---- */

  const isBox = (target: EventTarget | null) =>
    target instanceof HTMLInputElement && (target.type === "search" || target.type === "text");
  function focusin(event: FocusEvent) {
    if (!isBox(event.target)) return;
    shell.typing = true;
    shell.hide(1);
  }
  function focusout(event: FocusEvent) {
    if (!isBox(event.target)) return;
    shell.typing = false;
    if (window.scrollY < 12) shell.hide(0);
  }

  /* ---- Tab to tab with a finger ---- */

  let swipe: {
    from: Tab;
    to: Tab | null;
    el: HTMLElement | null;
    width: number;
    /// The finger let go, and it goes through.
    through: boolean;
  } | null = null;
  const slid = new Glide(0, () => slide(slid.at));

  /// Something under the finger scrolls sideways by itself: a shelf, the chips.
  function scrollsItself(start: Element): boolean {
    for (let el: Element | null = start; el && el !== stage; el = el.parentElement) {
      if (el instanceof HTMLInputElement) return true;
      if (el.scrollWidth > el.clientWidth + 1 && /auto|scroll/.test(getComputedStyle(el).overflowX)) return true;
    }
    return false;
  }

  function slide(dx: number) {
    if (!swipe) return;
    const { from, width } = swipe;
    const at = TABS.indexOf(from);
    const to = dx === 0 ? swipe.to : (TABS[at + (dx < 0 ? 1 : -1)] ?? null);
    if (to !== swipe.to) {
      release(swipe.el);
      swipe.to = to;
      swipe.el = to && (els[to] ?? null);
      swipe.el?.classList.add("beside");
      if (swipe.el) swipe.el.style.top = `${window.scrollY - (kept.get(to!) ?? 0)}px`;
    }
    const own = els[from];
    if (own) own.style.transform = `translateX(${dx.toFixed(1)}px)`;
    if (swipe.el) swipe.el.style.transform = `translateX(${(dx + (dx < 0 ? width : -width)).toFixed(1)}px)`;
    along(clamp(at - dx / width, 0, TABS.length - 1));
  }

  function along(at: number) {
    shell.tab.set(at);
    shell.search.set(Math.max(0, 1 - Math.abs(at - TABS.indexOf("explore"))));
  }

  function release(el: HTMLElement | null) {
    if (!el) return;
    el.classList.remove("beside");
    el.style.top = "";
    el.style.transform = "";
  }

  /// The end of a swipe, all at once: the page beside becomes the page, at its own place.
  function settle() {
    if (!swipe) return;
    slid.stop();
    const { from, to, el, through } = swipe;
    if (through && to) flushSync(() => nav.toTab(to === "home" ? `#/${nav.feed}` : `#/${to}`));
    release(els[from]);
    release(el);
    stage?.classList.remove("swiping");
    swipe = null;
    along(TABS.indexOf(nav.tab));
  }

  /// The song a finger pulls (RM2-D23).
  let song: Song | null = null;

  const swipes: Drags = {
    claim(finger, start) {
      if (!stage || scrollsItself(start)) return false;
      const on = songAt(start);
      const move = meaning(on ? "song" : "page", finger.axis!, finger.sign, { lone: false, onTab: !nav.top });
      if (move === "add") {
        song = on;
        return true;
      }
      if (move !== "tab") return false;
      settle();
      TABS.forEach((tab) => loaded.add(tab));
      flushSync();
      swipe = { from: nav.tab, to: null, el: null, width: stage.clientWidth, through: false };
      slid.set(0);
      stage.classList.add("swiping");
      shell.hide(0);
      return true;
    },
    drag(finger) {
      song?.pull(finger.dx);
      if (!swipe) return;
      const beside = TABS[TABS.indexOf(swipe.from) + (finger.dx < 0 ? 1 : -1)];
      // Beyond the first and the last the page only gives a little.
      slid.set(beside ? clamp(finger.dx, -swipe.width, swipe.width) : finger.dx * 0.2);
    },
    end(finger, time, lifted) {
      song?.drop(lifted && swiped(SWIPES.add, finger.dx, finger.speed("x", time)) > 0);
      song = null;
      if (!swipe) return;
      const { width, to } = swipe;
      const way = lifted && to ? swiped(tabRule(width), finger.dx, finger.speed("x", time)) : 0;
      const goal = way * width;
      swipe.through = way !== 0;
      const ms = Math.max(140, 300 * Math.sqrt(Math.abs(goal - slid.at) / width));
      slid.to(goal, ms, undefined, settle);
    },
    /// Its menu opens for a finger that rests on a song (RM2-D15). The dots have it already.
    hold(start) {
      const on = start.closest(".icon-btn") ? null : songAt(start);
      on?.menu();
      return on !== null;
    },
  };
</script>

<!-- The page beside comes along with a finger; for a keyboard the tabs do the same. -->
<main
  bind:this={stage}
  use:drags={swipes}
  inert={covered}
  ontouchstart={() => shell.touch(true)}
  ontouchend={() => shell.touch(false)}
  ontouchcancel={() => shell.touch(false)}
  onfocusin={focusin}
  onfocusout={focusout}
>
  {#each TABS as tab (tab)}
    {#if loaded.has(tab)}
      <div class="sheet" class:top={top === tab} inert={top !== tab} bind:this={els[tab]}>
        {@render tabPage(tab)}
      </div>
    {/if}
  {/each}
  {#each nav.pages as page (page.key)}
    <div class="sheet over" class:top={top === page.key} inert={top !== page.key} bind:this={els[page.key]}>
      {@render openPage(page)}
    </div>
  {/each}
</main>

<style>
  main {
    position: relative;
    /* Tall enough that the address bar can hide on a short page too. */
    min-height: 100vh;
    min-height: 100lvh;
    overflow: clip;
  }
  .sheet {
    position: absolute;
    left: 0;
    right: 0;
    top: 0;
    visibility: hidden;
    touch-action: pan-y pinch-zoom;
  }
  .sheet.top {
    position: relative;
    visibility: visible;
  }
  .sheet:global(.beside) {
    visibility: visible;
  }
  main:global(.under) .sheet {
    visibility: hidden;
  }
  main:global(.swiping) .sheet:is(.top, :global(.beside)) {
    will-change: transform;
  }
  /* A list that is out of sight loads no further. */
  .sheet:not(.top) :global(.sentinel) {
    display: none;
  }
  /* A page under others keeps its place in every list, but nothing of it is laid out. */
  .over:not(.top) {
    content-visibility: hidden;
  }
</style>
