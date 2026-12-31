<script lang="ts">
  import { formatTotalDuration } from "../../lib/format";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromTrack } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { PagedTracks } from "../paged.svelte";
  import { SongList } from "../songList.svelte";

  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api } = remote;

  async function load() {
    const [playlist, paged] = await Promise.all([
      api.getPlaylist(id),
      // No dedupe: a track added twice plays twice.
      new PagedTracks((offset, limit) => api.getPlaylistTracksPage(id, offset, limit), fromTrack).first(),
    ]);
    return { playlist, paged };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const playlist = $derived(found?.playlist ?? null);
  const list = new SongList(remote, () => found?.paged.rows ?? [], { paging: () => found?.paged ?? null, whole: true });
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={playlist?.title ?? ""}
    image={art(playlist?.squareImage ?? playlist?.image, 640)}
    note={playlist
      ? [
          t("kind.playlist"),
          t("common.trackCount", { count: playlist.numberOfTracks }),
          playlist.duration > 0 ? formatTotalDuration(playlist.duration) : "",
        ]
          .filter(Boolean)
          .join(" · ")
      : ""}
    text={playlist?.description ?? ""}
    {list}
    find={list}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children()}
      <TrackList {list} />
    {/snippet}
  </Loader>
</div>
