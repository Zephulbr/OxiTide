<script lang="ts">
  import { api } from "../api";
  import type { ArtistRef } from "../refs";
  import { tidalId } from "../refs";
  import type { Route } from "../nav.svelte";
  import { primaryArtistRoute, type LinkSource } from "../queueLinks";
  import ArtistLinks from "./ArtistLinks.svelte";
  import NameLink from "./NameLink.svelte";

  /// A queue/history item's artists: one link each when the item carries
  /// refs, else the joined string as a single link to the primary artist,
  /// resolved on click (name-links spec NL-D8). A ref from another source
  /// without its own refs has no page to resolve, so its name stays text.
  let {
    item,
    go,
    focusable = true,
    nested = false,
  }: {
    item: LinkSource;
    go: (route: Route) => void;
    focusable?: boolean;
    nested?: boolean;
  } = $props();

  const artists = $derived(item.artist_refs === undefined ? [] : item.artist_refs);
  const resolvable = $derived(tidalId(item.track_id) !== null);

  async function openPrimary() {
    const route = await primaryArtistRoute(item, api.getTrack);
    if (route) go(route);
  }

  function open(ref: ArtistRef) {
    go({ name: "artist", id: ref });
  }
</script>

{#if artists.length > 0}
  <ArtistLinks {artists} onOpen={open} {focusable} {nested} />
{:else if item.artist && resolvable}
  <NameLink label={item.artist} onOpen={() => void openPrimary()} {focusable} {nested} />
{:else if item.artist}
  <span>{item.artist}</span>
{/if}
