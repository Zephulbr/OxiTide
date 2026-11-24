<script lang="ts">
  import { formatTotalDuration } from "../../lib/format";
  import DetailHead from "../components/DetailHead.svelte";
  import Loader from "../components/Loader.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromSummary } from "../convert";
  import { hrefFor, localRoute } from "../routes";
  import { t } from "../i18n.svelte";

  /// One album of the Local library: its tracks in album order, from `library_album`.
  /// `id` is the part of the ref after `local:`.
  let { id }: { id: string } = $props();
  const { api } = useRemote();

  async function load() {
    const { album, tracks } = await api.libraryAlbum(`local:${id}`);
    return { album, rows: tracks.map(fromSummary) };
  }
</script>

<div class="page">
  <Loader {load} key={id}>
    {#snippet children({ album, rows })}
      <DetailHead
        image={art(album.art, 640)}
        title={album.title}
        kind={t("kind.album")}
        subtitle={[
          album.year,
          t("common.trackCount", { count: album.track_count ?? rows.length }),
          formatTotalDuration(rows.reduce((total, row) => total + row.duration, 0)),
        ]
          .filter(Boolean)
          .join(" · ")}
      />
      <p class="artists">
        {#each album.artists ?? [] as link, i (link.ref)}
          {@const route = localRoute("artist", link.ref)}
          {#if i > 0}<span class="muted">, </span>{/if}
          {#if route}<a href={hrefFor(route)}>{link.name}</a>{:else}{link.name}{/if}
        {:else}
          {album.artist}
        {/each}
      </p>
      <TrackList tracks={rows} numbered />
    {/snippet}
  </Loader>
</div>

<style>
  .artists {
    margin: -4px 0 16px;
    text-align: center;
    font-weight: 600;
    color: var(--accent);
  }
</style>
