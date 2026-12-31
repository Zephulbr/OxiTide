<script lang="ts">
  import Icon, { type IconName } from "../../lib/components/Icon.svelte";
  import Loader from "../components/Loader.svelte";
  import LocalGrid from "../components/LocalGrid.svelte";
  import TileGrid from "../components/TileGrid.svelte";
  import { useRemote } from "../context";
  import { localAlbumTile, localArtistTile } from "../convert";
  import { remoteI18n, t, type RemoteKey } from "../i18n.svelte";
  import { LibraryChoice, ownPlaylists, SHELVES, SORTS, tidalShelf, type Dated, type Shelf, type Sort } from "../library.svelte";
  import { hrefFor, type RemoteRoute } from "../routes";
  import type { Source } from "../sources.svelte";
  import { tidalId } from "../../lib/refs";
  import { TileList } from "../tileList.svelte";
  import { onMount, untrack } from "svelte";

  /// Everything that is yours, on one page (RM2-D25): keys for the long lists, and a shelf of playlists, albums or
  /// artists under them, from TIDAL or from the PC's own files. Where it comes from, its order and its search are at the
  /// bottom, among the page's keys.
  const { api, actions, keys, sources } = useRemote();
  const choice = new LibraryChoice(sources);

  const NAMES = {
    playlists: "library.playlists",
    albums: "library.albums",
    artists: "library.artists",
  } as const satisfies Record<Shelf, RemoteKey>;
  const SORT_NAMES = {
    recent: "library.sortRecent",
    name: "library.sortName",
    artist: "library.sortArtist",
  } as const satisfies Record<Sort, RemoteKey>;
  const EMPTY = {
    playlists: "common.empty",
    albums: "favorites.noAlbums",
    artists: "favorites.noArtists",
  } as const satisfies Record<Shelf, RemoteKey>;
  const FILTER = {
    playlists: "filter.playlists",
    albums: "filter.albums",
    artists: "filter.artists",
  } as const satisfies Record<Shelf, RemoteKey>;

  /* ---- TIDAL's shelves and OxiTide's playlists come whole, so the phone can look in them; the PC's files come page
     by page ---- */

  const comesWhole = $derived(choice.source === "tidal" || choice.shelf === "playlists");
  let whole = $state.raw<Dated[] | null>(null);
  const list = new TileList(
    () => (whole ? choice.sorted(whole, remoteI18n.locale) : []),
    () => t(FILTER[choice.shelf]),
    () => choice.shelf === "albums",
  );
  $effect.pre(() => {
    void [choice.source, choice.shelf];
    untrack(() => (list.query = ""));
  });

  onMount(() =>
    keys.tab("library", {
      get title() {
        return t("tab.library");
      },
      get source() {
        return sources.both ? { now: choice.source, use: (source: Source) => choice.use(source) } : null;
      },
      get sort() {
        return { label: t("library.sort"), run: pickSort };
      },
      get find() {
        return comesWhole ? list : null;
      },
    }),
  );

  /* ---- What the keys say about their lists. Without an answer they say nothing. ---- */

  let plays = $state(0);
  let files = $state(0);
  $effect(() => {
    void api.getHistoryPage(0, 1).then((page) => (plays = page.total)).catch(() => {});
  });
  $effect(() => {
    if (choice.source === "tidal") untrack(() => void actions.hearts.ensure());
    else {
      const page = { offset: 0, limit: 1 };
      void api.libraryTracks({ sort: "title", direction: "ascending", page }).then((it) => (files = it.total)).catch(() => {});
    }
  });

  interface Way {
    label: string;
    icon: IconName;
    route: RemoteRoute;
    note: string;
  }
  const ways = $derived.by<Way[]>(() => {
    const tidal = choice.source === "tidal";
    const hearted = [...actions.hearts.tracks].filter((ref) => tidalId(ref) !== null).length;
    return [
      tidal
        ? {
            label: t("library.tracks"),
            icon: "heart",
            route: { name: "favorites", kind: "tracks" },
            note: hearted ? t("common.trackCount", { count: hearted }) : "",
          }
        : {
            label: t("library.tracks"),
            icon: "music",
            route: { name: "local-tracks" },
            note: files ? t("common.trackCount", { count: files }) : "",
          },
      {
        label: t("library.mixesKey"),
        icon: "cassette-tape",
        route: tidal ? { name: "favorites", kind: "mixes" } : { name: "local-mixes" },
        note: t(tidal ? "library.fromTidal" : "library.fromFiles"),
      },
      {
        label: t("library.recentKey"),
        icon: "history",
        route: { name: "history" },
        note: plays ? t("common.trackCount", { count: plays }) : "",
      },
    ];
  });

  function pickSort() {
    actions.sheet = {
      title: t("library.sort"),
      items: SORTS[choice.shelf].map((sort) => ({
        label: t(SORT_NAMES[sort]),
        chosen: sort === choice.sort,
        run: () => choice.sortBy(sort),
      })),
    };
  }
</script>

<div class="page keyed">
  <h1 class="tab-title">{t("tab.library")}</h1>

  <nav class="ways" aria-label={t("tab.library")}>
    {#each ways as way (hrefFor(way.route))}
      <a class="key" href={hrefFor(way.route)}>
        <Icon name={way.icon} size={22} />
        <span class="words">
          <b class="ellipsis">{way.label}</b>
          <small class="muted">{way.note}</small>
        </span>
      </a>
    {/each}
  </nav>

  <div class="chips" role="group" aria-label={t("feed.browse")}>
    {#each SHELVES[choice.source] as shelf (shelf)}
      <button class="key" class:primary={choice.shelf === shelf} aria-pressed={choice.shelf === shelf} onclick={() => choice.show(shelf)}>
        {t(NAMES[shelf])}
      </button>
    {/each}
  </div>

  {#if comesWhole}
    {@const { shelf, source } = choice}
    <Loader
      load={() => (source === "tidal" ? tidalShelf(api, shelf) : ownPlaylists(api))}
      key={[source, shelf, shelf === "playlists" && actions.playlistsRev].join()}
      bind:value={whole}
    >
      {#snippet children(tiles)}
        {#if tiles.length === 0}
          <p class="muted">{t(source === "tidal" ? EMPTY[shelf] : "library.noOxitide")}</p>
        {:else}
          <TileGrid {list} />
        {/if}
      {/snippet}
    </Loader>
  {:else if choice.shelf === "artists"}
    <LocalGrid
      key={`artists-${choice.sort}`}
      load={(page) =>
        api.libraryArtists({ include_track_artists: false, sort: choice.sort === "name" ? "name" : "recently_added", page })}
      tile={localArtistTile}
    />
  {:else}
    <LocalGrid
      key={`albums-${choice.sort}`}
      load={(page) => api.libraryAlbums({ ...choice.albumOrder, page })}
      tile={localAlbumTile}
    />
  {/if}
</div>

<style>
  .ways {
    /* Three beside each other, or as many as have room for their names. */
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin: 14px 0 0;
  }
  .ways a {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    flex: 1 1 0;
    min-width: min-content;
    max-width: 100%;
    min-height: 86px;
    padding: 13px 12px 11px;
    border-radius: 14px;
  }
  @media (max-width: 339px) {
    .ways a {
      padding-inline: 9px;
    }
  }
  .ways a :global(svg) {
    color: var(--accent);
  }
  .ways a:focus-visible {
    border-radius: 14px;
  }
  .words {
    display: block;
    min-width: 0;
  }
  b,
  small {
    display: block;
    line-height: 1.3;
  }
  b {
    font-size: 14px;
    font-weight: 650;
  }
  small {
    min-height: 1.3em;
    overflow-wrap: anywhere;
    font-size: 12px;
  }
  .chips {
    margin-top: 14px;
    margin-bottom: 6px;
  }
</style>
