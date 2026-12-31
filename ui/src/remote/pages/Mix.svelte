<script lang="ts">
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromTrack } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { SongList } from "../songList.svelte";

  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api } = remote;

  async function load() {
    const mix = await api.getMix(id);
    return { mix, rows: mix.tracks.map(fromTrack) };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const list = new SongList(remote, () => found?.rows ?? [], { whole: true });
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={found?.mix.title ?? ""}
    image={art(found?.mix.artwork, 640)}
    note={found ? [t("kind.mix"), t("common.trackCount", { count: found.rows.length })].join(" · ") : ""}
    {list}
    find={list}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children()}
      <TrackList {list} />
    {/snippet}
  </Loader>
</div>
