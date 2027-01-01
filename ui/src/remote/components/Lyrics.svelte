<script lang="ts">
  import { untrack } from "svelte";
  import type { LyricsDto, RemoteTrack, TrackRef } from "../../lib/api";
  import { activeLine } from "../../lib/lyrics";
  import { useRemote } from "../context";
  import { SLOP } from "../gestures";
  import { t } from "../i18n.svelte";
  import { motion } from "../motion";

  /// The lyrics in the player (RM2-D30). Timed ones follow the song, and a tap on a line goes there. A finger that
  /// scrolls them stops the following, as does the focus on one of the lines, and a key takes it up again.
  let {
    track,
    /// Beside the queue, out of sight, they ask for nothing and follow nothing.
    seen = true,
    follows = $bindable(true),
  }: { track: RemoteTrack; seen?: boolean; follows?: boolean } = $props();
  const { api, store, actions } = useRemote();

  /// How often the line is looked for: a line is on its way for some seconds, but it has to come on time.
  const LOOK_MS = 200;
  /// Where the line is, from the top of the box.
  const PLACE = 0.34;

  let lyrics = $state<LyricsDto | null>(null);
  let status = $state<"loading" | "none" | "ready" | "error">("loading");
  let box = $state<HTMLElement | null>(null);
  let list = $state<HTMLOListElement | null>(null);
  let active = $state(-1);

  /// Every state event (pause, volume) brings a new `track` object for the
  /// same song; only a new id refetches.
  const trackId = $derived(track.trackId);
  const playing = $derived(store.state?.playing ?? false);

  /// The song they were last asked for.
  let got: TrackRef | null = null;
  $effect(() => {
    const id = trackId;
    if (!seen || got === id) return;
    got = id;
    const { title, artist, album, durationSecs } = untrack(() => track);
    status = "loading";
    lyrics = null;
    active = -1;
    follows = true;
    api
      .getLyrics(id, title, artist, album, durationSecs)
      .then((found) => {
        if (id !== track.trackId) return void (got = got === id ? null : got);
        lyrics = found;
        status = found && found.lines.length > 0 ? "ready" : "none";
      })
      .catch(() => {
        if (got === id) got = null;
        if (id === track.trackId) status = "error";
      });
  });

  $effect(() => {
    const timed = lyrics?.synced ? lyrics.lines : null;
    void store.state?.positionMs;
    if (!timed || !seen) return;
    const look = () => (active = activeLine(timed, store.positionAt()));
    untrack(look);
    if (!playing) return;
    const tick = setInterval(look, LOOK_MS);
    return () => clearInterval(tick);
  });

  let first = true;
  $effect(() => {
    if (!seen) return void (first = true);
    const line = list?.children[Math.max(0, active)];
    if (!follows || !box || !(line instanceof HTMLElement) || !lyrics?.synced) return;
    const behavior = first || motion(1) === 0 ? "auto" : "smooth";
    first = false;
    box.scrollTo?.({ top: line.offsetTop - box.clientHeight * PLACE, behavior });
  });

  function go(ms: number | null) {
    if (ms === null) return;
    store.noteSeek(ms);
    follows = true;
    void api.seek(ms).catch((e) => actions.fail(e));
  }

  const own = () => {
    if (lyrics?.synced) follows = false;
  };
  /// A finger that goes up or down scrolls them; one that goes sideways leads to the queue.
  let down: Touch | null = null;
  function moved(event: TouchEvent) {
    const now = event.touches[0];
    if (!down || !now) return;
    // At their top a finger down takes them down.
    if (box && box.scrollTop < 1 && now.clientY > down.clientY) return;
    const along = Math.abs(now.clientY - down.clientY);
    if (along >= SLOP && along >= Math.abs(now.clientX - down.clientX)) own();
  }
  const SCROLLS = ["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"];
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="lyrics scroller"
  bind:this={box}
  role="group"
  aria-label={t("np.lyrics")}
  ontouchstart={(event) => (down = event.touches[0] ?? null)}
  ontouchmove={moved}
  onwheel={own}
  onfocusin={(event) => event.target instanceof Element && event.target.matches(":focus-visible") && own()}
  onkeydown={(event) => SCROLLS.includes(event.key) && own()}
>
  {#if status === "loading"}
    <p class="muted">{t("lyrics.loading")}</p>
  {:else if status === "none"}
    <p class="muted">{t("lyrics.none")}</p>
  {:else if status === "error"}
    <p class="muted">{t("lyrics.unavailable")}</p>
  {:else if lyrics}
    <ol bind:this={list} dir={lyrics.rtl ? "rtl" : "auto"} class:synced={lyrics.synced}>
      {#each lyrics.lines as line, i (i)}
        <li aria-current={i === active ? "true" : undefined}>
          {#if lyrics.synced && line.time_ms !== null && line.text.trim()}
            <button onclick={() => go(line.time_ms)}>{line.text}</button>
          {:else}
            {line.text}
          {/if}
        </li>
      {/each}
    </ol>
  {/if}
</div>

<style>
  .scroller {
    position: relative;
    height: 100%;
    overflow-y: auto;
    overscroll-behavior: contain;
    touch-action: pan-y;
    scrollbar-width: none;
    padding: 10px 24px 0;
    /* What the focus moves to must not end up behind the keys at the bottom. */
    scroll-padding: 40px 0 calc(var(--keys) + 14px);
    mask-image: linear-gradient(transparent, #000 7%, #000 86%, transparent);
    -webkit-mask-image: linear-gradient(transparent, #000 7%, #000 86%, transparent);
  }
  .scroller::-webkit-scrollbar {
    display: none;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 12px 0 calc(var(--keys) + 34px);
  }
  /* The last line can come up to where the sung one stands. */
  ol.synced {
    padding-bottom: 60vh;
  }
  li {
    min-height: 1.3em;
    padding: 6px 0;
    font-size: 19px;
    font-weight: 600;
    line-height: 1.35;
  }
  .synced li {
    padding: 0;
    font-size: 23px;
    font-weight: 750;
    line-height: 1.28;
    letter-spacing: -0.015em;
    opacity: var(--remote-unsung);
    transition: opacity 0.24s;
  }
  .synced li[aria-current] {
    opacity: 1;
  }
  li button {
    display: block;
    width: 100%;
    padding: 9px 0;
    text-align: start;
    font-size: inherit;
    letter-spacing: inherit;
  }
  p {
    padding-top: 30%;
    text-align: center;
  }
</style>
