<script lang="ts">
  import { ARTIST_PICTURE_SIZE } from "../../lib/artwork";
  import type { Ref } from "../../lib/refs";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { art, fromSummary, localAlbumTile } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { PagedTracks } from "../paged.svelte";
  import { SongList } from "../songList.svelte";

  /// One artist of the Local library: their albums, from `library_artist`, and everything of theirs to play.
  /// `id` is the part of the ref after `local:`.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api, actions } = remote;
  const ref = $derived<Ref>(`local:${id}`);

  async function load() {
    void actions.hearts.ensure();
    const paged = new PagedTracks(
      (offset, limit) =>
        api.libraryTracks({ sort: "album", direction: "ascending", artist: ref, page: { offset, limit } }),
      fromSummary,
    );
    // Without them the page still has its albums.
    const [detail] = await Promise.all([api.libraryArtist(ref), paged.first().catch(() => {})]);
    return { ...detail, paged };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const list = new SongList(remote, () => found?.paged.rows ?? [], { paging: () => found?.paged ?? null });
</script>

<div class="page">
  <!-- A picture looked up on TIDAL (V2-D44) lacks 480 or 640 by its family; 750 is one both families have, and one of
       the PC's Local cover steps too. -->
  <PageHead
    look="picture"
    {seed}
    title={found?.artist.name ?? ""}
    image={art(found?.artist.art, ARTIST_PICTURE_SIZE)}
    {list}
    favorite={actions.hearts.artists.has(ref)}
    onfavorite={() => actions.heart({ kind: "artist", ref })}
  />
  <Loader {load} key={id} bind:value={found}>
    {#snippet children({ albums })}
      {#if albums.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf title={t("library.albums")} tiles={albums.map(localAlbumTile)} grid />
      {/if}
    {/snippet}
  </Loader>
</div>
