<script lang="ts">
  import { formatTotalDuration } from "../../lib/format";
  import { tidalDtoRef } from "../../lib/refs";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromTrack } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { hrefFor } from "../routes";
  import { SongList } from "../songList.svelte";

  let { id, seed = null }: { id: number; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api, actions } = remote;

  async function load() {
    void actions.hearts.ensure();
    const [album, tracks] = await Promise.all([api.getAlbum(id), api.getAlbumTracks(id)]);
    return { album, rows: tracks.map(fromTrack) };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const album = $derived(found?.album ?? null);
  const list = new SongList(remote, () => found?.rows ?? [], { whole: true });
  const artist = $derived(album?.artists[0] ?? null);
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={album?.title ?? ""}
    image={art(album?.cover, 640)}
    note={album
      ? [
          t("kind.album"),
          album.releaseDate?.slice(0, 4),
          t("common.trackCount", { count: album.numberOfTracks }),
          formatTotalDuration(album.duration),
        ]
          .filter(Boolean)
          .join(" · ")
      : ""}
    {list}
    find={list}
    more={artist
      ? [{ label: t("menu.goToArtist"), icon: "music", run: () => actions.go(hrefFor({ name: "artist", id: artist.id })) }]
      : []}
    favorite={actions.hearts.albums.has(tidalDtoRef(id))}
    onfavorite={() => actions.heart({ kind: "album", ref: tidalDtoRef(id) })}
  >
    {#snippet by()}
      {#each album?.artists ?? [] as artist, i (artist.id)}
        <span>{#if i > 0}<span class="muted">, </span>{/if}<a href={hrefFor({ name: "artist", id: artist.id })}>{artist.name}</a></span>
      {/each}
    {/snippet}
  </PageHead>
  <Loader {load} key={id} bind:value={found}>
    {#snippet children()}
      <TrackList {list} numbered />
    {/snippet}
  </Loader>
</div>
