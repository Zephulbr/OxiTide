<script lang="ts">
  import { useFrame, useRemote } from "../context";
  import { smooth } from "../dock";
  import type { Tab } from "../routes";
  import KeyBar from "./KeyBar.svelte";
  import SearchBar from "./SearchBar.svelte";
  import SmallPlayer from "./SmallPlayer.svelte";
  import TabPill from "./TabPill.svelte";

  /// What floats at the bottom of every page (RM2-D10, D11, D24): the tabs, over them the small player when
  /// something plays, and on Explore the search bar, elsewhere the page's own keys. It measures the screen for everything that lies over the page.
  let {
    onagain,
    onnear,
    onsettle,
  }: { /** Back to the top of its page; true when it was there already. */ onagain: (tab: Tab) => boolean; onnear: () => void; onsettle: (open: boolean, quick: boolean) => void } = $props();

  const { store } = useRemote();
  const { nav, shell } = useFrame();
  const track = $derived(store.state?.current ?? null);

  let root = $state<HTMLElement | null>(null);
  let ruler = $state<HTMLElement | null>(null);
  let shade = $state<HTMLElement | null>(null);
  let dim = $state<HTMLElement | null>(null);

  $effect(() => {
    if (!root || !ruler) return;
    const [line, screen] = [root, ruler];
    const measure = () => {
      const { width, height, top } = screen.getBoundingClientRect();
      shell.resize({ width, height, base: line.getBoundingClientRect().top - top });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const sized = new ResizeObserver(measure);
    sized.observe(screen);
    return () => sized.disconnect();
  });

  $effect(() => {
    if (!shade || !dim) return;
    const [under, over] = [shade, dim];
    return shell.watch(() => {
      const open = shell.player.at;
      under.style.opacity = ((1 - smooth(0, 0.6, open)) * (1 - shell.away.at)).toFixed(3);
      over.style.opacity = (open * 0.55).toFixed(3);
      over.style.visibility = open > 0 ? "visible" : "hidden";
    });
  });

  // With nothing playing there is no cover that could stay.
  $effect(() => {
    shell.empty = track === null;
    if (track === null) shell.hide(0);
  });

  /// A key that takes the focus has to be seen. (The search box makes its own room.)
  function focused(event: FocusEvent) {
    const { target } = event;
    if (target instanceof Element && !(target instanceof HTMLInputElement) && target.matches(":focus-visible")) shell.hide(0);
  }

  let bar = $state<SearchBar | null>(null);
  function again(tab: Tab) {
    // At the top already, Explore's key goes on to its search box.
    if (onagain(tab) && tab === "explore") bar?.focus();
  }

  // Safari lays the keyboard over the page (the others make the page shorter): what is typed in stays above it.
  $effect(() => {
    const seen = window.visualViewport;
    if (!seen || !root) return;
    const line = root;
    const lift = () => {
      const covered = shell.typing && seen.scale === 1 ? window.innerHeight - seen.height - seen.offsetTop : 0;
      line.style.translate = covered > 1 ? `0 ${-covered.toFixed(0)}px` : "";
    };
    seen.addEventListener("resize", lift);
    seen.addEventListener("scroll", lift);
    return () => {
      seen.removeEventListener("resize", lift);
      seen.removeEventListener("scroll", lift);
    };
  });
</script>

<i class="ruler" bind:this={ruler} aria-hidden="true"></i>
<div class="dock" bind:this={root} inert={nav.open.length > 0} onfocusin={focused}>
  <div class="shade" bind:this={shade}></div>
  <div class="dim" bind:this={dim}></div>
  <TabPill onagain={again} />
  {#if track}<SmallPlayer {track} {onnear} {onsettle} />{/if}
  <SearchBar bind:this={bar} />
  <KeyBar />
</div>

<style>
  .ruler {
    position: fixed;
    inset: 0;
    visibility: hidden;
    pointer-events: none;
  }
  /* A line at the screen's lowest edge. What stands on it is placed from there, so an address bar that comes and
     goes carries it along. */
  .dock {
    position: fixed;
    left: 0;
    right: 0;
    bottom: env(safe-area-inset-bottom);
    z-index: 20;
    height: 0;
    pointer-events: none;
  }
  .dim {
    position: fixed;
    inset: 0;
    visibility: hidden;
    background: rgb(var(--drop-ink));
  }
  .shade {
    position: absolute;
    left: 0;
    right: 0;
    bottom: calc(-1 * env(safe-area-inset-bottom));
    height: 94px;
    background: linear-gradient(0deg, color-mix(in srgb, var(--remote-shade) 72%, transparent), transparent);
  }
</style>
