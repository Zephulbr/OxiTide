<script lang="ts">
  import { formatTotalDuration } from "../../lib/format";
  import type { Ref } from "../../lib/refs";
  import Loader from "../components/Loader.svelte";
  import PageHead from "../components/PageHead.svelte";
  import TrackList from "../components/TrackList.svelte";
  import { useRemote } from "../context";
  import { art, fromSummary } from "../convert";
  import type { Seed } from "../coverFlight";
  import { t } from "../i18n.svelte";
  import { hrefFor, localRoute } from "../routes";
  import { SongList } from "../songList.svelte";

  /// One album of the Local library: its tracks in album order, from `library_album`.
  /// `id` is the part of the ref after `local:`.
  let { id, seed = null }: { id: string; seed?: Seed | null } = $props();
  const remote = useRemote();
  const { api, actions } = remote;

  const ref = $derived<Ref>(`local:${id}`);

  async function load() {
    void actions.hearts.ensure();
    const { album, tracks } = await api.libraryAlbum(ref);
    return { album, rows: tracks.map(fromSummary) };
  }

  let found = $state.raw<Awaited<ReturnType<typeof load>> | null>(null);
  const album = $derived(found?.album ?? null);
  const list = new SongList(remote, () => found?.rows ?? [], { whole: true });
  const artist = $derived(album?.artists?.[0] ? localRoute("artist", album.artists[0].ref) : null);
</script>

<div class="page">
  <PageHead
    look="cover"
    {seed}
    title={album?.title ?? ""}
    image={art(album?.art, 640)}
    note={album
      ? [
          t("kind.album"),
          album.year,
          t("common.trackCount", { count: album.track_count ?? list.rows.length }),
          formatTotalDuration(list.rows.reduce((total, row) => total + row.duration, 0)),
        ]
          .filter(Boolean)
          .join(" · ")
      : ""}
    {list}
    find={list}
    more={artist ? [{ label: t("menu.goToArtist"), icon: "music", run: () => actions.go(hrefFor(artist)) }] : []}
    favorite={actions.hearts.albums.has(ref)}
    onfavorite={() => actions.heart({ kind: "album", ref })}
  >
    {#snippet by()}
      {#each album?.artists ?? [] as link, i (link.ref)}
        {@const route = localRoute("artist", link.ref)}
        <span>{#if i > 0}<span class="muted">, </span>{/if}{#if route}<a href={hrefFor(route)}>{link.name}</a>{:else}{link.name}{/if}</span>
      {:else}
        {album?.artist ?? ""}
      {/each}
    {/snippet}
  </PageHead>
  <Loader {load} key={id} bind:value={found}>
    {#snippet children()}
      <TrackList {list} numbered />
    {/snippet}
  </Loader>
</div>
