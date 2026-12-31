<script lang="ts">
  import { untrack } from "svelte";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { fromHistory, fromSummary, fromTrack } from "../convert";
  import { t } from "../i18n.svelte";
  import { PagedTracks, type TrackPaging } from "../paged.svelte";
  import { SongList } from "../songList.svelte";

  /// A long list with a title and no cover (RM2-D25): the tracks you hearted on TIDAL, all of the PC's own, or what
  /// played lately.
  let { of }: { of: "tidal" | "local" | "recent" } = $props();
  const remote = useRemote();
  const { api } = remote;

  const LISTS = {
    tidal: {
      title: "library.tracks",
      empty: "favorites.noTracks",
      open: () => new PagedTracks(api.getFavoriteTracksPage, fromTrack, { dedupe: true }),
    },
    local: {
      title: "library.localTracks",
      empty: "common.empty",
      open: () =>
        new PagedTracks(
          (offset, limit) =>
            api.libraryTracks({ sort: "recently_added", direction: "descending", page: { offset, limit } }),
          fromSummary,
        ),
    },
    recent: {
      title: "library.recent",
      empty: "history.empty",
      // No dedupe: a song played twice is two plays.
      open: () => new PagedTracks(api.getHistoryPage, fromHistory),
    },
  } as const;
  const list = $derived(LISTS[of]);

  let found = $state.raw<(TrackPaging & Pick<PagedTracks<unknown>, "rows" | "total">) | null>(null);
  const songs = new SongList(remote, () => found?.rows ?? [], { paging: () => found });
</script>

<div class="page">
  <PageHead
    title={t(list.title)}
    note={found && found.total > 0 ? t("common.trackCount", { count: found.total }) : ""}
    list={songs}
    find={songs}
  />
  <Loader load={() => untrack(() => list.open().first())} key={of} bind:value={found}>
    {#snippet children(paged)}
      {#if paged.total === 0}
        <p class="muted">{t(list.empty)}</p>
      {:else}
        <TrackList list={songs} />
      {/if}
    {/snippet}
  </Loader>
</div>
