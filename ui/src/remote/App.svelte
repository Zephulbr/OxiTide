<script lang="ts">
  import { untrack } from "svelte";
  import { fade, fly } from "svelte/transition";
  import Icon from "../lib/components/Icon.svelte";
  import Backdrop from "./components/Backdrop.svelte";
  import { startDynamicColor } from "./dynamic.svelte";
  import { motion } from "./motion";
  import { RemoteActions } from "./actions.svelte";
  import { remoteApi } from "./api";
  import Dock from "./components/Dock.svelte";
  import Pager from "./components/Pager.svelte";
  import Player from "./components/Player.svelte";
  import Sheet from "./components/Sheet.svelte";
  import { provideFrame, provideRemote } from "./context";
  import { bottom } from "./dock";
  import { linkIn } from "./links";
  import { Nav, type OpenPage } from "./nav.svelte";
  import Album from "./pages/Album.svelte";
  import Artist from "./pages/Artist.svelte";
  import Favorites from "./pages/Favorites.svelte";
  import Feed from "./pages/Feed.svelte";
  import History from "./pages/History.svelte";
  import Library from "./pages/Library.svelte";
  import LocalAlbum from "./pages/LocalAlbum.svelte";
  import LocalAlbums from "./pages/LocalAlbums.svelte";
  import LocalArtist from "./pages/LocalArtist.svelte";
  import LocalMix from "./pages/LocalMix.svelte";
  import LocalMixes from "./pages/LocalMixes.svelte";
  import LocalArtists from "./pages/LocalArtists.svelte";
  import Mix from "./pages/Mix.svelte";
  import Playlist from "./pages/Playlist.svelte";
  import Playlists from "./pages/Playlists.svelte";
  import Search from "./pages/Search.svelte";
  import TidalPage from "./pages/TidalPage.svelte";
  import { TABS, type Tab } from "./routes";
  import { createClient, guessDeviceName, pairingToken } from "./rpc";
  import { GLIDE, OUT, Shell } from "./shell";
  import { sourcesKey } from "./sources";
  import { RemoteStore } from "./store.svelte";
  import { t, tSplit } from "./i18n.svelte";

  const client = createClient();
  const api = remoteApi(client.call);
  const store = new RemoteStore({ call: client.call });
  const actions = new RemoteActions(api);
  const nav = new Nav();
  const shell = new Shell();
  provideRemote({ api, store, actions });
  provideFrame({ nav, shell });
  store.onFavorite = (change) => actions.applyFavorite(change);
  actions.go = (href) => nav.go(href);
  actions.back = () => nav.back();
  startDynamicColor(api, store);

  let pairing = $state<{ token: string; error: string } | null>(null);

  async function pair(token: string) {
    pairing = { token, error: "" };
    try {
      await client.pair(token, guessDeviceName(navigator.userAgent));
      pairing = null;
      store.start();
    } catch (e) {
      pairing = { token, error: e instanceof Error ? e.message : String(e) };
    }
  }

  $effect(() => {
    const token = pairingToken(location.hash);
    // Never leave the pairing code in the address bar or history.
    if (token) history.replaceState(null, "", `${location.pathname}#/home`);
    const stop = untrack(() => nav.start());
    if (token) void pair(token);
    else store.start();
    const onVisible = () => {
      if (document.visibilityState !== "visible") return;
      store.wake();
      void checkSources();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", onVisible);
      store.stop();
    };
  });

  const ready = $derived(store.state !== null && store.phase !== "unpaired");
  const signedOut = $derived(store.state !== null && !store.state.loggedIn);
  const live = $derived(ready && !signedOut && store.phase === "live");

  /* ---- The tabs' pages load again when they are old, and when the PC's sources changed (RM2-D5) ---- */

  const OLD_MS = 30 * 60_000;
  let pager = $state<Pager | null>(null);
  const made = $state<Record<Tab, number>>({ home: 0, explore: 0, library: 0 });
  const madeAt: Record<Tab, number> = { home: Date.now(), explore: Date.now(), library: Date.now() };
  let sources = "";

  function renew(tab: Tab) {
    madeAt[tab] = Date.now();
    made[tab] += 1;
    pager?.forget(tab);
  }

  async function checkSources() {
    if (!untrack(() => live)) return;
    const found = await api.getSources().then(sourcesKey, () => "");
    if (!found) return;
    if (sources && found !== sources) TABS.forEach(renew);
    sources = found;
  }

  $effect(() => {
    if (live) void checkSources();
  });
  $effect(() => {
    const tab = nav.tab;
    if (nav.top) return;
    untrack(() => {
      if (Date.now() - madeAt[tab] > OLD_MS) renew(tab);
    });
  });

  /* ---- The player opens and closes: a finger, a tap, Back ---- */

  let near = $state(false);
  let full = $state(false);
  let started = false;

  function movePlayer(open: boolean, quick: boolean) {
    const goal = open ? 1 : 0;
    near = true;
    const ms = (open ? 480 : 360) * Math.max(0.35, Math.sqrt(Math.abs(goal - shell.player.at))) * (quick ? 0.62 : 1);
    shell.player.to(goal, ms, quick ? OUT : GLIDE, () => {
      if (!open) near = false;
    });
    if (open) nav.show("player");
    else nav.close("player");
  }

  $effect(() => {
    const open = nav.has("player");
    untrack(() => {
      // A reload with the player open, or the old address of Now Playing: it is there from the start.
      if (!started) shell.player.set(open ? 1 : 0);
      else if (shell.player.goal !== (open ? 1 : 0)) movePlayer(open, false);
      started = true;
    });
  });
  $effect(() => shell.watch(() => (full = shell.player.at >= 1)));

  /* ---- A sheet is a layer like any other ---- */

  $effect(() => {
    const open = actions.sheet !== null;
    untrack(() => (open ? nav.show("sheet") : nav.close("sheet")));
  });
  $effect(() => {
    if (!nav.has("sheet")) untrack(() => (actions.sheet = null));
  });

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    if (nav.open.length > 0 || nav.top) nav.back();
  }

  /// A link closes what lies over the page, and is one step of Back.
  function onclick(event: MouseEvent) {
    const href = linkIn(event);
    if (!href) return;
    event.preventDefault();
    nav.go(href);
  }

  /// A message keeps clear of whatever is at the bottom now. In the player the keys are there: it goes to the top.
  function clear(node: HTMLElement) {
    const stop = shell.watch(() => {
      node.classList.toggle("up", shell.player.at > 0.5);
      const over = shell.empty ? 88 : bottom(shell.room.width || 360, { away: shell.away.at }).clear;
      node.style.setProperty("--clear", `${over.toFixed(0)}px`);
    });
    return { destroy: stop };
  }
</script>

<svelte:window {onkeydown} {onclick} />

<Backdrop cover={store.state?.current?.cover ?? null} hidden={full} />

{#if pairing}
  <div class="screen">
    <Icon name="disc-3" size={48} />
    {#if pairing.error}
      <h1>{t("pair.failed")}</h1>
      <p class="muted">{pairing.error}</p>
      <button class="pill primary" onclick={() => pairing && pair(pairing.token)}>{t("common.tryAgain")}</button>
      <p class="muted small">{t("pair.newCode")}</p>
    {:else}
      <h1>{t("pair.pairing")}</h1>
      <p class="muted">{t("pair.approve")}</p>
    {/if}
  </div>
{:else if store.phase === "unpaired"}
  {@const [before, after] = tSplit("pair.howTo", "button")}
  <div class="screen">
    <Icon name="disc-3" size={48} />
    <h1>{t("pair.title")}</h1>
    <p class="muted">{before}<strong>{t("pair.button")}</strong>{after}</p>
  </div>
{:else if !ready}
  <div class="screen" aria-busy="true">
    <Icon name="disc-3" size={48} />
    <h1>{t("connect.title")}</h1>
    {#if store.phase === "connecting" && store.state === null}
      <p class="muted small">{t("connect.hint")}</p>
    {/if}
  </div>
{:else if signedOut}
  <div class="screen">
    <Icon name="log-out" size={48} />
    <h1>{t("connect.signIn")}</h1>
    <p class="muted">{store.session}</p>
  </div>
{:else}
  <div class="shell">
    {#if store.phase === "reconnecting"}
      <div class="banner" role="status">{t("connect.reconnecting")}</div>
    {:else if store.session}
      <div class="banner" role="status">{store.session}</div>
    {/if}
    <Pager bind:this={pager}>
      {#snippet tab(tab: Tab)}
        {#key made[tab]}
          {#if tab === "home"}
            <Feed source={nav.feed} />
          {:else if tab === "explore"}
            <Search />
          {:else}
            <Library />
          {/if}
        {/key}
      {/snippet}
      {#snippet page({ route }: OpenPage)}
        {#if route.name === "page"}
          <TidalPage path={route.path} title={route.title} />
        {:else if route.name === "history"}
          <History />
        {:else if route.name === "favorites"}
          <Favorites kind={route.kind} />
        {:else if route.name === "playlists"}
          <Playlists folder={route.folder} />
        {:else if route.name === "album"}
          <Album id={route.id} />
        {:else if route.name === "artist"}
          <Artist id={route.id} />
        {:else if route.name === "playlist"}
          <Playlist id={route.id} />
        {:else if route.name === "mix"}
          <Mix id={route.id} />
        {:else if route.name === "local-albums"}
          <LocalAlbums />
        {:else if route.name === "local-artists"}
          <LocalArtists />
        {:else if route.name === "local-album"}
          <LocalAlbum id={route.id} />
        {:else if route.name === "local-artist"}
          <LocalArtist id={route.id} />
        {:else if route.name === "local-mixes"}
          <LocalMixes />
        {:else if route.name === "local-mix"}
          <LocalMix id={route.id} />
        {/if}
      {/snippet}
    </Pager>
    <Dock onagain={(tab) => pager?.toTop(tab)} onnear={() => (near = true)} onsettle={movePlayer} />
    <Player {near} onsettle={movePlayer} />
    <Sheet />
    {#if actions.toast}
      <div class="toast" role="status" use:clear in:fly={{ y: 16, duration: motion(200) }} out:fade={{ duration: motion(160) }}>
        {actions.toast}
      </div>
    {/if}
  </div>
{/if}

<style>
  .screen {
    min-height: 100vh;
    min-height: 100dvh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 12px;
    padding: 32px;
    text-align: center;
    color: var(--text);
  }
  .screen :global(svg) {
    color: var(--accent);
  }
  .screen h1 {
    font-size: 26px;
  }
  .screen p {
    margin: 0;
    max-width: 34ch;
  }
  .small {
    font-size: 13px;
  }
  .screen,
  .shell {
    position: relative;
    z-index: 1;
  }
  .banner {
    position: sticky;
    top: 0;
    z-index: 15;
    padding: calc(6px + env(safe-area-inset-top)) 16px 6px;
    background: color-mix(in srgb, var(--warning) 22%, var(--bg));
    color: var(--text);
    font-size: 13px;
    text-align: center;
  }
  .toast {
    position: fixed;
    left: 50%;
    bottom: calc(var(--clear, 170px) + env(safe-area-inset-bottom));
    z-index: 50;
    width: max-content;
    max-width: calc(100% - 32px);
    padding: 10px 16px;
    border-radius: var(--radius-card);
    background: var(--remote-glass-solid);
    box-shadow: var(--shadow-glass);
    font-size: 14px;
    font-weight: 600;
    text-align: center;
    translate: -50% 0;
  }
  .toast:global(.up) {
    top: calc(68px + env(safe-area-inset-top));
    bottom: auto;
  }
</style>
