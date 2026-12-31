<script lang="ts">
  import { untrack } from "svelte";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { fromHistory, fromSummary, fromTrack } from "../convert";
  import { t } from "../i18n.svelte";
  import { PagedTracks, type TrackPaging } from "../paged.svelte";
  import type { TrackRef, TrackSummary } from "../../lib/api";
  import { SongList } from "../songList.svelte";

  /// A long list with a title and no cover (RM2-D25): the tracks you hearted on TIDAL, all of the PC's own, or what
  /// played lately. Of the PC's own a key leaves only the hearted ones (RM2-D26).
  let { of }: { of: "tidal" | "local" | "recent" } = $props();
  const remote = useRemote();
  const { api } = remote;
  let hearted = $state(false);

  /// The hearts are refs, the oldest first; the PC says what they are, a page at a time. One whose file is gone for
  /// good is nothing to show.
  function openHearted() {
    let refs: TrackRef[] | null = null;
    return new PagedTracks<TrackSummary>(async (offset, limit) => {
      refs ??= [...(await api.getFavoriteRefs("local")).tracks].reverse();
      const asked = refs.slice(offset, offset + limit);
      const found = asked.length > 0 ? await api.getTrackSummaries(asked) : [];
      return { items: found.filter((it) => it !== null), total: refs.length };
    }, fromSummary);
  }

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
  const HEARTED = { title: "library.localTracks", empty: "favorites.noTracks", open: openHearted } as const;
  const list = $derived(of === "local" && hearted ? HEARTED : LISTS[of]);

  let found = $state.raw<(TrackPaging & Pick<PagedTracks<unknown>, "rows" | "total">) | null>(null);
  const songs = new SongList(remote, () => found?.rows ?? [], { paging: () => found });
</script>

<div class="page">
  <PageHead
    title={t(list.title)}
    note={[
      list === HEARTED && t("library.onlyFavorites"),
      found && found.total > 0 && t("common.trackCount", { count: found.total }),
    ]
      .filter(Boolean)
      .join(" · ")}
    list={songs}
    find={songs}
    hearted={of === "local"
      ? { label: t("library.onlyFavorites"), on: hearted, toggle: () => (hearted = !hearted) }
      : null}
  />
  <Loader load={() => untrack(() => list.open().first())} key={list} bind:value={found}>
    {#snippet children(paged)}
      {#if paged.total === 0}
        <p class="muted">{t(list.empty)}</p>
      {:else}
        <TrackList list={songs} />
      {/if}
    {/snippet}
  </Loader>
</div>
