<script lang="ts">
  import Home from "../views/Home.svelte";
  import Album from "../views/Album.svelte";
  import Playlist from "../views/Playlist.svelte";
  import DeletedPlaylists from "../views/DeletedPlaylists.svelte";
  import OxitidePlaylist from "../views/OxitidePlaylist.svelte";
  import Artist from "../views/Artist.svelte";
  import ArtistAll from "../views/ArtistAll.svelte";
  import Explore from "../views/Explore.svelte";
  import Feed from "../views/Feed.svelte";
  import History from "../views/History.svelte";
  import CollectionAlbums from "../views/CollectionAlbums.svelte";
  import CollectionTracks from "../views/CollectionTracks.svelte";
  import Profiles from "../views/Profiles.svelte";
  import Playlists from "../views/Playlists.svelte";
  import Mixes from "../views/Mixes.svelte";
  import Mix from "../views/Mix.svelte";
  import Radio from "../views/Radio.svelte";
  import Purchases from "../views/Purchases.svelte";
  import SaveForLater from "../views/SaveForLater.svelte";
  import Settings from "../views/Settings.svelte";
  import NowPlaying from "../views/NowPlaying.svelte";
  import Section from "../views/Section.svelte";
  import TidalPage from "../views/TidalPage.svelte";
  import LocalAlbums from "../views/LocalAlbums.svelte";
  import LocalArtists from "../views/LocalArtists.svelte";
  import LocalTracks from "../views/LocalTracks.svelte";
  import LocalFolders from "../views/LocalFolders.svelte";
  import LocalTagHealth from "../views/LocalTagHealth.svelte";
  import LocalAlbum from "../views/LocalAlbum.svelte";
  import LocalArtist from "../views/LocalArtist.svelte";
  import LocalMix from "../views/LocalMix.svelte";
  import LocalMixes from "../views/LocalMixes.svelte";
  import { untrack } from "svelte";
  import { api } from "./api";
  import ErrorState from "./components/ErrorState.svelte";
  import { createCardActions, setCardActions } from "./cardActions";
  import { isLibraryRef } from "./localLibrary";
  import { isOxitidePlaylistRef } from "./refs";
  import { sources } from "./sources.svelte";
  import { applySnapshot, createScrollMemory, snapshotScroll, type ScrollSnapshot } from "./scrollMemory";
  import type { Nav } from "./nav.svelte";
  import type { Player } from "./player.svelte";
  import type { Favorites } from "./favorites.svelte";
  import type { PlaylistActions } from "./playlists.svelte";
  import type { CollectionTree } from "./collection.svelte";
  import type { CollectionActions } from "./collectionActions.svelte";
  import type { Toasts } from "./toasts.svelte";
  import type { QualityDisplay } from "./quality";

  /// The routed page, shared by the default shell and the Hi-Fi Rack shell.
  /// `nowPlaying` is false in Rack, whose deck expands instead (RK-D4).
  let {
    nav,
    player,
    favorites,
    playlistActions,
    collection,
    collectionActions,
    toasts,
    qualityDisplay,
    nowPlaying = true,
    scroller,
    onLogout,
    tidalSignedIn,
    onSignedIn,
    onTidalRemoved,
    onQualityDisplay,
  }: {
    nav: Nav;
    player: Player;
    favorites: Favorites;
    playlistActions: PlaylistActions;
    collection: CollectionTree;
    collectionActions: CollectionActions;
    toasts: Toasts;
    qualityDisplay: QualityDisplay;
    nowPlaying?: boolean;
    /// The element the page scrolls in, for per-entry scroll restoration.
    scroller?: () => HTMLElement | null;
    onLogout: () => void;
    /// TIDAL holds a session (the window's gate), for Settings → Sources' account row.
    tidalSignedIn: boolean;
    /// TIDAL signed in from Settings → Sources (the window's sign-in housekeeping).
    onSignedIn: () => void;
    /// TIDAL removed from Settings → Sources (the window's view after a sign-out).
    onTidalRemoved: () => void;
    onQualityDisplay: (mode: QualityDisplay) => void;
  } = $props();

  // Every page's album/playlist/mix cards share one play/queue/menu behaviour.
  // The deps are app-lifetime singletons, so reading them once is enough.
  // svelte-ignore state_referenced_locally
  setCardActions(createCardActions({ nav, toasts, favorites, playlistActions }));

  // The source list (get_sources, source_changed) is read by the sidebar, the
  // Local pages and the favorites store. Both shells mount this page, so it is
  // the one place the list starts.
  $effect(() => {
    untrack(() => sources.start());
  });

  // Route identity for the page-enter animation. ArtistAll tab switches are
  // deliberately excluded: the tab underline is that surface's only motion.
  const pageKey = $derived.by(() => {
    const route = nav.route;
    if (route.name === "section") return `section:${route.source}:${route.title}`;
    if (route.name === "page") return `page:${route.path}`;
    if ("id" in route) return `${route.name}:${route.id}`;
    return route.name;
  });

  // Now Playing covers the routed page instead of replacing it: the page stays
  // mounted (hidden), so closing reveals it as it was — no refetch, no spinner,
  // same scroll — under Now Playing's closing fade.
  const covered = $derived(nowPlaying && nav.nowPlayingOpen);
  /// Every open mounts a fresh Now Playing. Reopening mid-close (a quick
  /// double click on the cover) would otherwise resume the closing instance,
  /// which its outro has already pinned and faded out: an empty view. Keyed,
  /// the old one finishes its outro over the new one's entrance.
  let opens = 0;
  const nowPlayingKeys = $derived(covered ? [++opens] : []);
  let pageEl = $state<HTMLElement | null>(null);

  let coverSnapshot: { entry: number; offsets: ScrollSnapshot } | null = null;
  $effect.pre(() => {
    if (!covered) return;
    // Before the DOM update: `display: none` is about to drop the offsets.
    untrack(() => {
      coverSnapshot = { entry: nav.entry, offsets: snapshotScroll(scroller?.() ?? null, pageEl) };
    });
  });
  $effect(() => {
    if (covered) return;
    untrack(() => {
      const snapshot = coverSnapshot;
      coverSnapshot = null;
      if (!snapshot) return;
      if (snapshot.entry === nav.entry) applySnapshot(snapshot.offsets);
      else restoreEntry();
    });
  });

  // Per-entry scroll (App's `.main` only; Rack resets its own column): a new
  // entry starts at the top, back/forward returns to where it was left.
  const memory = createScrollMemory();
  let shownEntry = untrack(() => nav.entry);
  $effect.pre(() => {
    const entry = nav.entry;
    untrack(() => {
      const el = scroller?.();
      if (entry === shownEntry || !el) return;
      // A name link in Now Playing closes it and navigates in one update:
      // the page's offset is in the cover snapshot, not on the scroller.
      if (coverSnapshot) memory.save(shownEntry, coverSnapshot.offsets.find(([n]) => n === el)?.[1] ?? 0);
      else if (!covered) memory.save(shownEntry, el.scrollTop);
    });
  });
  $effect(() => {
    const entry = nav.entry;
    untrack(() => {
      if (entry === shownEntry) return;
      shownEntry = entry;
      // While covered the scroller shows Now Playing; uncovering restores.
      if (!covered) restoreEntry();
    });
  });
  $effect(() => () => memory.cancel());

  function restoreEntry() {
    const el = scroller?.();
    if (el && pageEl) memory.restore(nav.entry, el, pageEl);
  }

  /// A page that throws while drawing shows an error with Retry in its place
  /// and writes the error to the app log. Unbounded, the throw froze the page
  /// on its last frame ("Loading…") and broke later navigation until a
  /// restart (issue #10).
  function pageFailed(error: unknown) {
    const message = error instanceof Error ? error.message : String(error);
    // The route's name only: the log keeps ids out (pageKey carries them).
    const page = nav.route.name;
    console.error(`page ${page} failed to draw`, error);
    api.logPageError(page, message).catch(() => {});
  }
</script>

{#snippet failed(error: unknown, retry: () => void)}
  <div class="page-failed">
    <ErrorState message={error instanceof Error ? error.message : String(error)} onRetry={retry} />
  </div>
{/snippet}

{#each nowPlayingKeys as key (key)}<NowPlaying {player} {nav} {qualityDisplay} />{/each}
{#key pageKey}
  <div class="page" class:covered bind:this={pageEl} inert={covered}>
    <svelte:boundary onerror={pageFailed} {failed}>
    {#if nav.route.name === "home"}<Home {nav} {player} {toasts} {tidalSignedIn} />
    {:else if nav.route.name === "explore"}<Explore {nav} {player} {favorites} {playlistActions} {toasts} />
    {:else if nav.route.name === "feed"}<Feed {nav} />
    {:else if nav.route.name === "history"}<History {nav} {player} {toasts} tab={nav.route.tab} />
    {:else if nav.route.name === "albums"}<CollectionAlbums {nav} />
    {:else if nav.route.name === "tracks"}<CollectionTracks {nav} {player} {favorites} {playlistActions} {toasts} />
    {:else if nav.route.name === "local-albums"}<LocalAlbums genres={nav.route.genres ?? []} {nav} />
    {:else if nav.route.name === "local-artists"}<LocalArtists genres={nav.route.genres ?? []} {nav} {toasts} />
    {:else if nav.route.name === "local-tracks"}<LocalTracks genres={nav.route.genres ?? []} {nav} {player} {favorites} {toasts} {playlistActions} />
    {:else if nav.route.name === "local-folders"}<LocalFolders {nav} {player} {favorites} {toasts} {playlistActions} />
    {:else if nav.route.name === "local-folder"}<LocalFolders {nav} {player} {favorites} {toasts} {playlistActions} folderId={nav.route.id} folderLabel={nav.route.label ?? ""} trail={nav.route.trail ?? []} />
    {:else if nav.route.name === "local-tag-health"}<LocalTagHealth {nav} {toasts} />
    {:else if nav.route.name === "deleted-playlists"}<DeletedPlaylists {toasts} />
    {:else if nav.route.name === "local-mixes"}<LocalMixes {nav} {toasts} />
    {:else if nav.route.name === "local-mix"}<LocalMix id={nav.route.id} {nav} {player} {favorites} {toasts} {playlistActions} />
    {:else if nav.route.name === "profiles"}<Profiles {nav} {toasts} />
    {:else if nav.route.name === "mixes"}<Mixes {nav} {player} {toasts} />
    {:else if nav.route.name === "purchases"}<Purchases {nav} />
    {:else if nav.route.name === "later"}<SaveForLater {nav} {player} {favorites} {playlistActions} {toasts} kind={nav.route.kind} />
    {:else if nav.route.name === "playlists"}<Playlists {nav} {playlistActions} actions={collectionActions} playing={player.state.playing} />
    {:else if nav.route.name === "folder"}<Playlists {nav} {playlistActions} actions={collectionActions} playing={player.state.playing} folderId={nav.route.id} folderLabel={nav.route.label ?? ""} />
    {:else if nav.route.name === "section"}<Section source={nav.route.source} title={nav.route.title} {nav} {player} {toasts} />
    {:else if nav.route.name === "page"}<TidalPage path={nav.route.path} title={nav.route.title} {nav} {player} {toasts} />
    {:else if nav.route.name === "album"}{#if isLibraryRef(nav.route.id)}<LocalAlbum id={nav.route.id} {nav} {player} {favorites} {toasts} {playlistActions} />{:else}<Album id={nav.route.id} {nav} {player} {favorites} {playlistActions} {toasts} />{/if}
    {:else if nav.route.name === "mix"}<Mix id={nav.route.id} {nav} {player} {favorites} {playlistActions} {toasts} />
    {:else if nav.route.name === "radio"}<Radio id={nav.route.id} {nav} {player} {favorites} {playlistActions} {toasts} />
    {:else if nav.route.name === "playlist"}{#if isOxitidePlaylistRef(nav.route.id)}<OxitidePlaylist {nav} id={nav.route.id} {player} {favorites} {playlistActions} {toasts} />{:else}<Playlist {nav} id={nav.route.id} {player} {favorites} {playlistActions} {toasts} {collection} />{/if}
    {:else if nav.route.name === "artist"}{#if isLibraryRef(nav.route.id)}<LocalArtist id={nav.route.id} {nav} {player} {favorites} {toasts} {playlistActions} />{:else}<Artist id={nav.route.id} {nav} {player} {favorites} {playlistActions} {toasts} />{/if}
    {:else if nav.route.name === "artist-all"}{#key nav.route.id}<ArtistAll id={nav.route.id} tab={nav.route.tab} {nav} {player} {favorites} {playlistActions} {toasts} />{/key}
    {:else if nav.route.name === "settings"}<Settings {player} {toasts} {onLogout} {tidalSignedIn} {onSignedIn} {onTidalRemoved} {onQualityDisplay} onOpenTagHealth={() => nav.goto({ name: "local-tag-health" })} />{/if}
    </svelte:boundary>
  </div>
{/key}

<style>
  .page-failed {
    padding: 32px 24px;
  }
</style>
