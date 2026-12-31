<script lang="ts">
  import type { OxitidePlaylist } from "../../lib/api";
  import { formatTotalDuration } from "../../lib/format";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { entryRows } from "../oxitide";
  import { PagedTracks } from "../paged.svelte";
  import { SongList } from "../songList.svelte";

  /// One of OxiTide's own playlists (RM2-D26): songs from TIDAL and from the PC's files, in one list. `id` is the part
  /// of the ref after `oxitide:`.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api, sources } = remote;

  async function load() {
    let playlist: OxitidePlaylist | null = null;
    // No dedupe: a song added twice plays twice.
    const paged = new PagedTracks(
      async (offset, limit) => {
        const page = await api.oxitidePlaylist(`oxitide:${id}`, { offset, limit });
        playlist = page.playlist;
        return { items: await entryRows(api, sources.tidal, page.entries.items), total: page.entries.total };
      },
      (row) => row,
    );
    await paged.first();
    return { playlist: playlist as OxitidePlaylist | null, paged };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const playlist = $derived(found?.playlist ?? null);
  const list = new SongList(remote, () => found?.paged.rows ?? [], { paging: () => found?.paged ?? null, whole: true });
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={playlist?.name ?? ""}
    image={art(playlist?.covers[0], 640)}
    note={playlist
      ? [
          "OxiTide",
          t("common.trackCount", { count: playlist.count }),
          // The PC does not say how long it is: known once all of it is here.
          found?.paged.done && playlist.count > 0 ? formatTotalDuration(list.rows.reduce((sum, row) => sum + row.duration, 0)) : "",
        ]
          .filter(Boolean)
          .join(" · ")
      : ""}
    text={playlist?.description ?? ""}
    {list}
    find={list}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children({ paged })}
      {#if paged.total === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <TrackList {list} />
      {/if}
    {/snippet}
  </Loader>
</div>
