<script lang="ts">
  import { tidalDtoRef } from "../../lib/refs";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import Shelf from "../components/Shelf.svelte";
  import TrackRow from "../components/TrackRow.svelte";
  import { useRemote } from "../context";
  import { albumTile, artistImage, artistTile, fromTrack } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { SongList } from "../songList.svelte";

  let { id, seed = null }: { id: number; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api, actions } = remote;

  async function load() {
    void actions.hearts.ensure();
    const [artist, top, albums, singles, similar] = await Promise.all([
      api.getArtist(id),
      api.getArtistTopTracksPage(id, 0, 10),
      api.getArtistAlbumsAll(id, "albums"),
      api.getArtistAlbumsAll(id, "eps_and_singles").catch(() => []),
      api.getSimilarArtists(id).catch(() => []),
    ]);
    return { artist, top: top.items.map(fromTrack), albums, singles, similar };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const list = new SongList(remote, () => found?.top ?? []);

  async function radio() {
    try {
      const tracks = await api.getArtistRadio(id);
      await actions.play(tracks.map(fromTrack));
    } catch (e) {
      actions.fail(e);
    }
  }
</script>

<div class="page">
  <PageHead
    look="picture"
    {seed}
    title={found?.artist.name ?? ""}
    image={found ? artistImage(found.artist) : ""}
    {list}
    second={{ label: t("artist.radio"), icon: "radio", run: radio }}
    favorite={actions.hearts.artists.has(tidalDtoRef(id))}
    onfavorite={() => actions.heart({ kind: "artist", ref: tidalDtoRef(id) })}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children({ top, albums, singles, similar })}
      {#if top.length > 0}
        <h2 class="section-title">{t("artist.topTracks")}</h2>
        {#each top as row, i (row.trackId)}
          <TrackRow track={row} index={i} onplay={() => list.playRow(row)} />
        {/each}
      {/if}
      {#if albums.length > 0}<Shelf title={t("library.albums")} tiles={albums.map(albumTile)} />{/if}
      {#if singles.length > 0}<Shelf title={t("artist.singles")} tiles={singles.map(albumTile)} />{/if}
      {#if similar.length > 0}<Shelf title={t("artist.fansAlsoLike")} tiles={similar.map(artistTile)} />{/if}
    {/snippet}
  </Loader>
</div>
