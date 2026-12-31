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
  import { Flights, tapped } from "./coverFlight";
  import { bottom, smooth } from "./dock";
  import { Keys } from "./keys.svelte";
  import { linkIn } from "./links";
  import { Nav, type OpenPage } from "./nav.svelte";
  import Album from "./pages/Album.svelte";
  import Artist from "./pages/Artist.svelte";
  import Explore from "./pages/Explore.svelte";
  import Feed from "./pages/Feed.svelte";
  import Folder from "./pages/Folder.svelte";
  import Library from "./pages/Library.svelte";
  import LocalAlbum from "./pages/LocalAlbum.svelte";
  import LocalArtist from "./pages/LocalArtist.svelte";
  import LocalMix from "./pages/LocalMix.svelte";
  import OxitidePlaylist from "./pages/OxitidePlaylist.svelte";
  import Mix from "./pages/Mix.svelte";
  import Mixes from "./pages/Mixes.svelte";
  import Playlist from "./pages/Playlist.svelte";
  import Songs from "./pages/Songs.svelte";
  import TidalPage from "./pages/TidalPage.svelte";
  import { TABS, type Tab } from "./routes";
  import { createClient, guessDeviceName, pairingToken } from "./rpc";
  import { Search } from "./search.svelte";
  import { GLIDE, OUT, Shell } from "./shell";
  import { sourcesKey } from "./sources";
  import { Sources } from "./sources.svelte";
  import { RemoteStore } from "./store.svelte";
  import { textSize } from "./textSize.svelte";
  import { t, tSplit } from "./i18n.svelte";

  const client = createClient();
  const api = remoteApi(client.call);
  const store = new RemoteStore({ call: client.call });
  const sources = new Sources(api);
  const actions = new RemoteActions(api, sources);
  const nav = new Nav();
  const shell = new Shell();
  const flights = new Flights();
  provideRemote({ api, store, actions, sources, search: new Search(api, sources), keys: new Keys() });
  provideFrame({ nav, shell });
  store.onFavorite = (change) => actions.hearts.heard(change);
  actions.go = (href) => nav.go(href);
  actions.back = () => nav.back();
  startDynamicColor(api, store);
  textSize.look();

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

  /// The address named no page (a bare one, or a pairing link).
  let bare = $state(false);

  $effect(() => {
    const token = pairingToken(location.hash);
    bare = token !== null || /^#?\/?$/.test(location.hash);
    // Never leave the pairing code in the address bar or history.
    if (token) history.replaceState(null, "", `${location.pathname}#/home`);
    const stop = untrack(() => nav.start());
    if (token) void pair(token);
    else store.start();
    const onVisible = () => {
      if (document.visibilityState !== "visible") return;
      textSize.look();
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
  /// Which page a bare address opens depends on the PC's sources, so it waits for them.
  const placed = $derived(!bare || sources.asked);

  /* ---- The tabs' pages load again when they are old, and when the PC's sources changed (RM2-D5) ---- */

  const OLD_MS = 30 * 60_000;
  let pager = $state<Pager | null>(null);
  const made = $state<Record<Tab, number>>({ home: 0, explore: 0, library: 0 });
  const madeAt: Record<Tab, number> = { home: Date.now(), explore: Date.now(), library: Date.now() };
  let known = "";

  function renew(tab: Tab) {
    madeAt[tab] = Date.now();
    made[tab] += 1;
    pager?.forget(tab);
  }

  async function checkSources() {
    if (!untrack(() => ready && !signedOut)) return;
    const list = await sources.ask();
    if (!list) return;
    const found = sourcesKey(list);
    if (known && found !== known) TABS.forEach(renew);
    // Without TIDAL there is little on Home: the Library is where a bare address leads (RM2-D23).
    if (bare && !known && !sources.tidal && nav.tab === "home" && !nav.top) nav.toTab("#/library");
    known = found;
  }

  $effect(() => {
    if (live || (ready && !signedOut && !sources.asked)) void untrack(checkSources);
  });
  // While it was away it heard of no hearts.
  $effect(() => {
    if (live) void untrack(() => actions.hearts.again());
  });
  $effect(() => {
    const tab = nav.tab;
    if (nav.top) return;
    untrack(() => {
      if (Date.now() - madeAt[tab] > OLD_MS) renew(tab);
    });
  });

  /* ---- The player opens and closes: a finger, a tap, Back ---- */

  /// How high the line about the connection is, while it shows.
  let banner = $state(0);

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
    const from = tapped(event.target);
    const under = nav.top?.key;
    nav.go(href);
    const { top } = nav;
    if (from && top && top.key !== under) flights.open(top.key, from);
  }

  /// Over what the lyrics have at the bottom of the player (*Follow the song*).
  const PANEL_CLEAR = 72;

  /// A message keeps clear of whatever is at the bottom now. Under the big cover the keys are there, and so is a sheet
  /// (`sheet`): it goes to the top. Over the queue it is at the bottom, where the thumb can press what it offers.
  function clear(node: HTMLElement, sheet: boolean) {
    const place = () => {
      const player = shell.player.at > 0.5;
      const panel = player && shell.panel.at > 0.5;
      node.classList.toggle("up", sheet || (player && !panel));
      const away = shell.away.at;
      const bar = 62 * Math.max(shell.search.at, shell.keys.at) * (1 - smooth(0.4, 1, away));
      const page = (shell.empty ? 88 : bottom(shell.room.width || 360, { away }).clear) + bar;
      node.style.setProperty("--clear", `${(panel ? PANEL_CLEAR : page).toFixed(0)}px`);
    };
    const stop = shell.watch(place);
    return {
      update(open: boolean) {
        sheet = open;
        place();
      },
      destroy: stop,
    };
  }
</script>

<svelte:window {onkeydown} {onclick} onresize={() => textSize.look()} />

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
{:else if !ready || (!signedOut && !placed)}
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
  <div class="shell" style:--banner={`${banner}px`}>
    {#if store.phase === "reconnecting"}
      <div class="banner" role="status" bind:offsetHeight={banner}>{t("connect.reconnecting")}</div>
    {:else if store.session}
      <div class="banner" role="status" bind:offsetHeight={banner}>{store.session}</div>
    {/if}
    <Pager bind:this={pager} {flights}>
      {#snippet tab(tab: Tab)}
        {#key made[tab]}
          {#if tab === "home"}
            <Feed source={nav.feed} />
          {:else if tab === "explore"}
            <Explore />
          {:else}
            <Library />
          {/if}
        {/key}
      {/snippet}
      {#snippet page({ key, route }: OpenPage)}
        {@const seed = flights.seed(key)}
        {#if route.name === "page"}
          <TidalPage path={route.path} title={route.title} />
        {:else if route.name === "history"}
          <Songs of="recent" />
        {:else if route.name === "local-tracks"}
          <Songs of="local" />
        {:else if route.name === "favorites"}
          {#if route.kind === "tracks"}<Songs of="tidal" />{:else}<Mixes of="tidal" />{/if}
        {:else if route.name === "local-mixes"}
          <Mixes of="local" />
        {:else if route.name === "playlists"}
          <Folder id={route.folder} {seed} />
        {:else if route.name === "album"}
          <Album id={route.id} {seed} />
        {:else if route.name === "artist"}
          <Artist id={route.id} {seed} />
        {:else if route.name === "playlist"}
          <Playlist id={route.id} {seed} />
        {:else if route.name === "oxitide"}
          <OxitidePlaylist id={route.id} {seed} />
        {:else if route.name === "mix"}
          <Mix id={route.id} {seed} />
        {:else if route.name === "local-album"}
          <LocalAlbum id={route.id} {seed} />
        {:else if route.name === "local-artist"}
          <LocalArtist id={route.id} {seed} />
        {:else if route.name === "local-mix"}
          <LocalMix id={route.id} {seed} />
        {/if}
      {/snippet}
    </Pager>
    <Dock onagain={() => pager?.toTop() ?? false} onnear={() => (near = true)} onsettle={movePlayer} />
    <Player {near} onsettle={movePlayer} />
    <Sheet />
    {#if actions.toast}
      <div class="toast" role="status" use:clear={actions.sheet !== null} in:fly={{ y: 16, duration: motion(200) }} out:fade={{ duration: motion(160) }}>
        {actions.toast}
        {#if actions.toastKey}
          <button onclick={() => actions.runToast()}>{actions.toastKey.label}</button>
        {/if}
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
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 12px;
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
  .toast button {
    flex: none;
    min-width: 44px;
    min-height: 44px;
    margin: -12px -8px -12px 0;
    padding: 0 8px;
    font-weight: 750;
    color: var(--accent);
  }
  .toast:global(.up) {
    top: calc(68px + env(safe-area-inset-top));
    bottom: auto;
  }
</style>
