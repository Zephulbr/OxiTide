<script lang="ts">
  import DetailHead from "../components/DetailHead.svelte";
  import Loader from "../components/Loader.svelte";
  import Shelf from "../components/Shelf.svelte";
  import { useRemote } from "../context";
  import { art, localAlbumTile } from "../convert";
  import { t } from "../i18n.svelte";

  /// One artist of the Local library: their albums, from `library_artist`.
  /// `id` is the part of the ref after `local:`.
  let { id }: { id: string } = $props();
  const { api } = useRemote();

  async function load() {
    return api.libraryArtist(`local:${id}`);
  }
</script>

<div class="page">
  <Loader {load} key={id}>
    {#snippet children({ artist, albums })}
      <DetailHead image={art(artist.art, 640)} title={artist.name} kind={t("kind.artist")} round />
      {#if albums.length === 0}
        <p class="muted">{t("common.empty")}</p>
      {:else}
        <Shelf title={t("library.albums")} tiles={albums.map(localAlbumTile)} grid />
      {/if}
    {/snippet}
  </Loader>
</div>
